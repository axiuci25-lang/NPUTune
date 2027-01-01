# 功耗目标压测：启动带隔离配置的 NPUTune（软件功耗目标），叠加 CPU/NPU/混合负载，
# 解析 JSONL 遥测并输出统计报告到 build\stress\run-<时间戳>\（samples.jsonl、summary.json、summary.txt）。
#
# 用法：
#   pwsh -File scripts\stress-power-target.ps1 -Mode cpu   -Seconds 60 -PowerTargetW 5 -CpuWorkers 4
#   pwsh -File scripts\stress-power-target.ps1 -Mode npu   -Seconds 60 -PowerTargetW 5
#   pwsh -File scripts\stress-power-target.ps1 -Mode mixed -Seconds 60 -PowerTargetW 5 -CpuWorkers 4
#
# 注意：5 W 是软件策略目标（实时读数超限后降档并告警），不是硬件硬限幅；
# 压测时会看到超限样本，这是预期现象，报告会统计超限占比、降档分布与平均功耗。
param(
    [ValidateSet('cpu', 'npu', 'mixed')]
    [string]$Mode = 'cpu',
    [double]$Seconds = 60,
    [double]$PowerTargetW = 5.0,
    [int]$SampleIntervalMs = 1000,
    [int]$CpuWorkers = 4,
    [string]$MsiPath = '',
    [string]$ExePath = '',
    [string]$PythonExe = '',
    [switch]$AllowCpuFallback,
    [switch]$FailIfAvgExceeds,
    [switch]$ReuseExistingExe
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

function Get-ActiveSchemeGuid {
    $out = (powercfg /getactivescheme) -join ' '
    $m = [regex]::Match($out, '[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}')
    if (-not $m.Success) { throw "无法读取当前电源方案：$out" }
    return $m.Value.ToLower()
}
function Restore-Scheme([string]$guid) {
    if ((Get-ActiveSchemeGuid) -eq $guid) { return }
    & powercfg /setactive $guid *> $null
    if ($LASTEXITCODE -ne 0) {
        $out = powercfg -duplicatescheme e9a42b02-d5df-448d-aa00-03f14749eb61 2>&1
        $m = [regex]::Match("$out", '[0-9a-fA-F-]{36}')
        if ($m.Success) { & powercfg /setactive $m.Value *> $null }
    }
}
function Read-JsonlSamples([string]$path) {
    if (-not (Test-Path $path)) { return @() }
    $items = @()
    foreach ($line in (Get-Content $path -Encoding UTF8 -ErrorAction SilentlyContinue)) {
        if (-not $line.Trim()) { continue }
        try { $items += ($line | ConvertFrom-Json) } catch {}
    }
    return $items
}
function Get-Percentile([double[]]$values, [double]$p) {
    if ($values.Count -eq 0) { return 0.0 }
    $sorted = @($values | Sort-Object)
    $rank = [math]::Min($sorted.Count - 1, [math]::Max(0, [int][math]::Ceiling($p * $sorted.Count) - 1))
    return [double]$sorted[$rank]
}

if ($Seconds -lt 5) { throw '-Seconds 至少 5 秒。' }
if ($PowerTargetW -lt 0.5 -or $PowerTargetW -gt 45) { throw '-PowerTargetW 需在 0.5..45 W。' }
if ($SampleIntervalMs -lt 250 -or $SampleIntervalMs -gt 300000) { throw '-SampleIntervalMs 需在 250..300000 ms（0 表示关闭采样，压测不使用）。' }

# 选择可执行文件：显式 ExePath > 默认安装目录 > dist\app-image
$exe = $null
$installRoot = $null
if ($ExePath) {
    if (-not (Test-Path $ExePath)) { throw "找不到 -ExePath：$ExePath" }
    $exe = (Resolve-Path $ExePath).Path
    $installRoot = Split-Path -Parent $exe
} elseif (Test-Path "$env:LOCALAPPDATA\NPUTune\NPUTune.exe") {
    $exe = "$env:LOCALAPPDATA\NPUTune\NPUTune.exe"
    $installRoot = Split-Path -Parent $exe
} elseif (Test-Path (Join-Path $root 'dist\app-image\NPUTune\NPUTune.exe')) {
    $exe = Join-Path $root 'dist\app-image\NPUTune\NPUTune.exe'
    $installRoot = Split-Path -Parent $exe
} else {
    throw '找不到 NPUTune.exe：请先安装 MSI 或运行 scripts\build.ps1，或传 -ExePath。'
}

# Python（压测负载用；NPU/mixed 需要 onnx、numpy、带 OpenVINO EP 的 onnxruntime）
if (-not $PythonExe) {
    if ($env:NPUTUNE_PYTHON) { $PythonExe = $env:NPUTUNE_PYTHON }
    else {
        $cmd = Get-Command python -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($cmd) { $PythonExe = $cmd.Source } else { throw '找不到 python；请设置 -PythonExe 或 NPUTUNE_PYTHON。' }
    }
}
if (-not (Test-Path $PythonExe)) { throw "找不到 Python：$PythonExe" }

$running = Get-Process NPUTune -ErrorAction SilentlyContinue
if ($running) { throw '检测到 NPUTune 正在运行，请先退出再压测，避免单实例冲突。' }

$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$runDir = Join-Path $root "build\stress\run-$stamp"
New-Item -ItemType Directory -Force $runDir | Out-Null
$dataDir = Join-Path $runDir 'appdata'
$cfgDir = Join-Path $dataDir 'NPUTune'
New-Item -ItemType Directory -Force $cfgDir | Out-Null
$logPath = Join-Path $cfgDir 'logs\nputune.jsonl'
$summaryJsonPath = Join-Path $runDir 'summary.json'
$summaryTxtPath = Join-Path $runDir 'summary.txt'
$samplesCopyPath = Join-Path $runDir 'samples.jsonl'
$loadOutPath = Join-Path $runDir 'load_stdout.log'
$loadErrPath = Join-Path $runDir 'load_stderr.log'
$loadGen = Join-Path $root 'python\load_gen.py'
if (-not (Test-Path $loadGen)) { throw "找不到 $loadGen" }

@{ minimize_to_tray = $false; sample_interval_ms = $SampleIntervalMs; power_target_w = $PowerTargetW; theme = 'dark'; autostart = $false } |
    ConvertTo-Json | Set-Content (Join-Path $cfgDir 'config.json') -Encoding UTF8

$beforeScheme = Get-ActiveSchemeGuid
$appProc = $null
$loadProc = $null
$loadStartedMs = 0
$loadEndedMs = 0
$loadExit = -1
$npuLoadOk = $null
$exitCode = 0
try {
    Write-Host "==> 启动 NPUTune：$exe" -ForegroundColor Cyan
    Write-Host "    隔离数据：$dataDir · 目标 $PowerTargetW W · 采样 ${SampleIntervalMs} ms" -ForegroundColor DarkGray
    $oldAppData = $env:APPDATA
    $oldCore = $env:NPUTUNE_CORE_DLL
    $oldOrt = $env:NPUTUNE_ORT_DLL
    try {
        $env:APPDATA = $dataDir
        Remove-Item Env:NPUTUNE_CORE_DLL -ErrorAction SilentlyContinue
        Remove-Item Env:NPUTUNE_ORT_DLL -ErrorAction SilentlyContinue
        $appProc = Start-Process -FilePath $exe -PassThru
    } finally {
        $env:APPDATA = $oldAppData
        if ($oldCore) { $env:NPUTUNE_CORE_DLL = $oldCore }
        if ($oldOrt) { $env:NPUTUNE_ORT_DLL = $oldOrt }
    }

    Write-Host '==> 等待模型就绪并输出带功耗目标的采样…' -ForegroundColor Cyan
    $deadline = (Get-Date).AddSeconds(45)
    $ready = $false
    while ((Get-Date) -lt $deadline) {
        $s = Read-JsonlSamples $logPath | Where-Object { $_.source -and ([double]$_.power_target_w -eq [double]$PowerTargetW) }
        $model = $s | Where-Object { $_.source -match 'model' } | Select-Object -Last 1
        if ($model) { $ready = $true; break }
        if ($appProc.HasExited) { throw 'NPUTune 启动后提前退出。' }
        Start-Sleep -Milliseconds 500
    }
    if (-not $ready) {
        $tail = (Read-JsonlSamples $logPath | Select-Object -Last 2 | ConvertTo-Json -Depth 4)
        throw "45 秒内未等到 source 含 model 且 power_target_w=$PowerTargetW 的采样。最后样本：`n$tail"
    }

    Write-Host "==> 启动负载：mode=$Mode · ${Seconds}s · CPU workers=$CpuWorkers" -ForegroundColor Cyan
    $loadArgs = @('-u', "`"$loadGen`"", '--mode', $Mode, '--seconds', [string]$Seconds, '--workers', [string]$CpuWorkers)
    $loadProc = Start-Process -FilePath $PythonExe -ArgumentList $loadArgs -PassThru -RedirectStandardOutput $loadOutPath -RedirectStandardError $loadErrPath -WindowStyle Hidden
    $loadStartedMs = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
    $waitSec = [int]($Seconds + 90)
    try { Wait-Process -Id $loadProc.Id -Timeout $waitSec -ErrorAction Stop } catch {}
    if (-not $loadProc.HasExited) {
        & taskkill /PID $loadProc.Id /T /F *> $null
        throw "负载进程超过 $waitSec 秒未结束：$loadOutPath / $loadErrPath"
    }
    $loadExit = $loadProc.ExitCode
    $loadEndedMs = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
    $loadText = ((Get-Content $loadOutPath -ErrorAction SilentlyContinue) -join "`n")
    $npuLoadOk = if ($Mode -in @('npu', 'mixed')) { ($loadText -match 'NPU providers=') -and ($loadText -notmatch 'NPU_UNAVAILABLE') } else { $null }
    Write-Host "    负载完成 exit=$loadExit · NPU负载=$npuLoadOk · 用时 $([math]::Round(($loadEndedMs - $loadStartedMs) / 1000.0, 1))s" -ForegroundColor DarkGray
    if ($Mode -in @('npu', 'mixed') -and -not $npuLoadOk) {
        $note = ($loadText -split "`n" | Where-Object { $_ -match 'NPU_UNAVAILABLE' } | Select-Object -First 1)
        if ($Mode -eq 'npu' -and -not $AllowCpuFallback) { throw "NPU 负载不可用：$note（可加 -AllowCpuFallback 忽略）" }
        Write-Host "    注意：NPU 负载不可用，$note" -ForegroundColor Yellow
    }
    if ($Mode -eq 'cpu' -and $loadExit -ne 0) { throw "CPU 负载进程异常退出 exit=$loadExit（$loadErrPath）" }

    # 负载结束后再收集 2 秒回落样本
    Start-Sleep -Seconds 2

    Write-Host '==> 正常关闭 NPUTune 并恢复电源方案' -ForegroundColor Cyan
    if ($appProc -and -not $appProc.HasExited) {
        $winProc = Get-Process NPUTune -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith($installRoot, [StringComparison]::OrdinalIgnoreCase) -and $_.MainWindowTitle -like '*NPUTune*' } | Select-Object -First 1
        $closed = $false
        if ($winProc) { $closed = [bool]$winProc.CloseMainWindow() }
        $deadline = (Get-Date).AddSeconds(15)
        while ((Get-Date) -lt $deadline) {
            if ($appProc.HasExited) { break }
            Start-Sleep -Milliseconds 300
        }
        if (-not $appProc.HasExited) {
            Write-Host '    窗口未在 15 秒内正常退出，强制结束并手动恢复电源方案。' -ForegroundColor Yellow
            Stop-Process -Id $appProc.Id -Force -ErrorAction SilentlyContinue
            Start-Sleep -Milliseconds 800
        }
    }
    $afterScheme = Get-ActiveSchemeGuid
    if ($afterScheme -ne $beforeScheme) {
        Restore-Scheme $beforeScheme
        Write-Host "    已手动恢复电源方案 $beforeScheme" -ForegroundColor Yellow
    } else {
        Write-Host "    进程已退出 · 电源方案未变（$afterScheme）" -ForegroundColor DarkGray
    }
} catch {
    Write-Host "FAIL: $($_.Exception.Message)" -ForegroundColor Red
    $exitCode = 1
} finally {
    if ($loadProc -and -not $loadProc.HasExited) { try { & taskkill /PID $loadProc.Id /T /F *> $null } catch {} }
    if ($appProc -and -not $appProc.HasExited) { try { Stop-Process -Id $appProc.Id -Force -ErrorAction SilentlyContinue } catch {} }
    try { Restore-Scheme $beforeScheme } catch {}
}

# 无论成败都尽量输出已有样本报告
$report = $null
if (Test-Path $logPath) {
    Copy-Item $logPath $samplesCopyPath -Force
    $all = Read-JsonlSamples $logPath
    $windowStart = if ($loadStartedMs -gt 0) { $loadStartedMs - 1500 } else { 0 }
    $windowEnd = if ($loadEndedMs -gt 0) { $loadEndedMs + 1000 } else { [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() }
    $period = @($all | Where-Object {
            $_.ts -and ([double]$_.power_target_w -eq [double]$PowerTargetW) -and
            ([int64]$_.ts -ge $windowStart) -and ([int64]$_.ts -le $windowEnd)
        })
    $loaded = @($period | Where-Object { $_.source -match 'model' })
    $targetSamples = if ($loaded.Count -gt 0) { $loaded } else { $period }

    $power = [double[]]@($targetSamples | ForEach-Object { [double]$_.package_power_w })
    $cpu = [double[]]@($targetSamples | ForEach-Object { [double]$_.cpu_util_pct })
    $npu = [double[]]@($targetSamples | ForEach-Object { [double]$_.npu_util_pct })
    $temps = [double[]]@($targetSamples | ForEach-Object { if ($null -ne $_.temp_c) { [double]$_.temp_c } })
    $exceeded = @($targetSamples | Where-Object { $_.power_target_exceeded -eq $true })
    $enforcing = @($targetSamples | Where-Object { $_.power_target_enforcing -eq $true })
    $overVals = [double[]]@($exceeded | ForEach-Object { [math]::Max(0.0, [double]$_.package_power_w - [double]$_.power_target_w) })
    $capCounts = @{}
    foreach ($s in $targetSamples) {
        $k = if ($s.cpu_cap) {
            "max$($s.cpu_cap.max_pct)%/cores$($s.cpu_cap.cores_pct)%/boost$($s.cpu_cap.boost_mode)"
        } elseif ($s.cpu_cap_max_pct) {
            "max$($s.cpu_cap_max_pct)%"
        } else { 'none' }
        if (-not $capCounts.ContainsKey($k)) { $capCounts[$k] = 0 }
        $capCounts[$k]++
    }

    function Get-Avg([double[]]$a) { if ($a.Count -eq 0) { 0.0 } else { ($a | Measure-Object -Average).Average } }
    $avgPower = if ($power.Count -eq 0) { 0.0 } else { Get-Avg $power }
    $maxPower = if ($power.Count -eq 0) { 0.0 } else { ($power | Measure-Object -Maximum).Maximum }
    $minPower = if ($power.Count -eq 0) { 0.0 } else { ($power | Measure-Object -Minimum).Minimum }
    $avgCpu = if ($cpu.Count -eq 0) { 0.0 } else { Get-Avg $cpu }
    $avgNpu = if ($npu.Count -eq 0) { 0.0 } else { Get-Avg $npu }
    $avgTemp = if ($temps.Count -eq 0) { 0.0 } else { Get-Avg $temps }
    $maxTemp = if ($temps.Count -eq 0) { 0.0 } else { ($temps | Measure-Object -Maximum).Maximum }
    $avgOver = if ($overVals.Count -eq 0) { 0.0 } else { Get-Avg $overVals }
    $maxOver = if ($overVals.Count -eq 0) { 0.0 } else { ($overVals | Measure-Object -Maximum).Maximum }
    $levelCounts = @{}
    foreach ($s in $targetSamples) {
        $k = [string]$s.level
        if (-not $levelCounts.ContainsKey($k)) { $levelCounts[$k] = 0 }
        $levelCounts[$k]++
    }
    $classCounts = @{}
    foreach ($s in $targetSamples) {
        $k = if ($s.load_class) { [string]$s.load_class } else { 'unknown' }
        if (-not $classCounts.ContainsKey($k)) { $classCounts[$k] = 0 }
        $classCounts[$k]++
    }
    $sourceCounts = @{}
    foreach ($s in $targetSamples) {
        $k = if ($s.source) { [string]$s.source } else { 'unknown' }
        if (-not $sourceCounts.ContainsKey($k)) { $sourceCounts[$k] = 0 }
        $sourceCounts[$k]++
    }

    $report = [ordered]@{
        generated_at        = (Get-Date).ToString('o')
        mode                = $Mode
        exe                 = $exe
        target_w            = $PowerTargetW
        tolerance_w         = 0.15
        sample_interval_ms  = $SampleIntervalMs
        load_seconds        = $Seconds
        cpu_workers         = $CpuWorkers
        load_exit_code      = $loadExit
        npu_load_ok         = $npuLoadOk
        load_window_ms      = @($loadStartedMs, $loadEndedMs)
        samples_total       = $targetSamples.Count
        duration_s          = if ($targetSamples.Count -ge 2) { ([double]$targetSamples[-1].ts - [double]$targetSamples[0].ts) / 1000.0 } else { 0.0 }
        package_power_w     = [ordered]@{
            min      = [math]::Round($minPower, 2)
            avg      = [math]::Round($avgPower, 2)
            max      = [math]::Round($maxPower, 2)
            p50      = [math]::Round((Get-Percentile $power 0.50), 2)
            p95      = [math]::Round((Get-Percentile $power 0.95), 2)
        }
        exceeded_samples    = $exceeded.Count
        exceeded_pct        = if ($targetSamples.Count -gt 0) { [math]::Round(100.0 * $exceeded.Count / $targetSamples.Count, 1) } else { 0.0 }
        enforcing_samples   = $enforcing.Count
        enforcing_pct       = if ($targetSamples.Count -gt 0) { [math]::Round(100.0 * $enforcing.Count / $targetSamples.Count, 1) } else { 0.0 }
        cpu_cap_profile_counts = $capCounts
        exceeded_avg_over_w = [math]::Round($avgOver, 2)
        exceeded_max_over_w = [math]::Round($maxOver, 2)
        avg_package_plus_tolerance = [math]::Round($avgPower - $PowerTargetW - 0.15, 2)
        cpu_util_avg_pct    = [math]::Round($avgCpu, 1)
        npu_util_avg_pct    = [math]::Round($avgNpu, 1)
        temp_avg_c          = [math]::Round($avgTemp, 1)
        temp_max_c          = [math]::Round($maxTemp, 1)
        level_counts        = $levelCounts
        load_class_counts   = $classCounts
        source_counts       = $sourceCounts
        artifacts           = [ordered]@{
            samples_jsonl = $samplesCopyPath
            summary_json  = $summaryJsonPath
            summary_txt   = $summaryTxtPath
            load_stdout   = $loadOutPath
            load_stderr   = $loadErrPath
        }
    }
    $report | ConvertTo-Json -Depth 6 | Set-Content $summaryJsonPath -Encoding UTF8

    $sb = [System.Collections.Generic.List[string]]::new()
    $sb.Add("NPUTune 功耗目标压测报告  $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss')")
    $sb.Add("模式=$Mode · 时长=${Seconds}s · CPU workers=$CpuWorkers · 目标=$PowerTargetW W（容差 0.15 W）· 采样=${SampleIntervalMs} ms")
    $sb.Add("样本数=$($targetSamples.Count) · 窗口 $([math]::Round(($report.duration_s), 1)) s · 负载 exit=$loadExit · NPU负载=$npuLoadOk")
    $sb.Add("封装功耗 W：min=$($report.package_power_w.min)  p50=$($report.package_power_w.p50)  avg=$($report.package_power_w.avg)  p95=$($report.package_power_w.p95)  max=$($report.package_power_w.max)")
    $sb.Add("超目标样本：$($exceeded.Count) / $($targetSamples.Count)（$($report.exceeded_pct)%）· 超出均值 +$([math]::Round($avgOver,2)) W · 最大 +$([math]::Round($maxOver,2)) W")
    $sb.Add("功耗目标强制生效：$($enforcing.Count) / $($targetSamples.Count)（$($report.enforcing_pct)%）· 处理器限制档：" + (($capCounts.GetEnumerator() | Sort-Object Name | ForEach-Object { "$($_.Key)=$($_.Value)" }) -join ' '))
    $sb.Add("CPU 利用率均值=$([math]::Round($avgCpu,1))% · NPU 利用率均值=$([math]::Round($avgNpu,1))% · 温度 avg=$([math]::Round($avgTemp,1))°C max=$([math]::Round($maxTemp,1))°C")
    $sb.Add("档位分布：" + (($levelCounts.GetEnumerator() | Sort-Object Name | ForEach-Object { "L$($_.Key)=$($_.Value)" }) -join ' '))
    $sb.Add("负载分类：" + (($classCounts.GetEnumerator() | Sort-Object Name | ForEach-Object { "$($_.Key)=$($_.Value)" }) -join ' '))
    $sb.Add('说明：W 数值为软件策略目标而非硬件寄存器限幅；超目标时按目标启用分级处理器限制档（如 5 W → 关睿频 + 最大状态 20% + 核心上限 25%），NPU 满载或平台底噪高于目标时仍可能超出，报告如实统计实测值。')
    $sb -join "`n" | Set-Content $summaryTxtPath -Encoding UTF8
    Get-Content $summaryTxtPath | ForEach-Object { Write-Host $_ }
    Write-Host "报告目录：$runDir" -ForegroundColor Cyan

    if ($targetSamples.Count -eq 0) {
        Write-Host 'FAIL: 时间窗口内没有可用采样。' -ForegroundColor Red
        $exitCode = 1
    } elseif ($FailIfAvgExceeds -and $avgPower -gt ($PowerTargetW + 0.15)) {
        Write-Host "FAIL: 平均封装功耗 $([math]::Round($avgPower,2)) W 超过目标+容差 $([math]::Round($PowerTargetW + 0.15, 2)) W。" -ForegroundColor Red
        $exitCode = 1
    }
} else {
    Write-Host 'FAIL: 未生成日志文件，无法产出报告。' -ForegroundColor Red
    $exitCode = 1
}
if ($exitCode -eq 0) { Write-Host 'PASS: 压测完成并生成报告。' -ForegroundColor Green }
exit $exitCode

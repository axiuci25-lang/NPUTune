# MSI 自动化回归：静默安装到隔离目录 -> 校验文件/版本/许可 -> 启动并验证 NPU 与功耗目标
# -> 正常关闭并确认电源方案恢复 -> JNI 探针 -> 卸载并确认清理干净。
#
# 前置：本机当前没有已安装的同版本 NPUTune（MSI 同一 ProductCode/版本不能重复安装）。
# 测试使用隔离的 %APPDATA% 目录，不会读写真实的 %APPDATA%\NPUTune 配置。
param(
    [string]$MsiPath = '',
    [string]$InstallDir = '',
    [switch]$AllowCpuFallback,
    [switch]$KeepInstalled
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$cargoToml = Get-Content "$root\rust\crates\nputune-core\Cargo.toml" -Raw
if ($cargoToml -notmatch '(?m)^version\s*=\s*"([^"]+)"') { throw '无法从 Cargo.toml 读取版本号' }
$appVersion = $Matches[1]
$tools = if ($env:NPUTUNE_TOOLS) { $env:NPUTUNE_TOOLS } else { "$env:USERPROFILE\DoubaoWork\tools" }
$jdkHome = if ($env:JDK21_HOME) { $env:JDK21_HOME } elseif (Test-Path "$tools\jdk21\jdk-21.0.13.1+2") { "$tools\jdk21\jdk-21.0.13.1+2" } else { throw '找不到 JDK 21（设置 JDK21_HOME）' }
if (-not $MsiPath) { $MsiPath = Join-Path $root "dist\NPUTune-$appVersion.msi" }
if (-not (Test-Path $MsiPath)) { throw "找不到 MSI：$MsiPath（先运行 scripts\build.ps1）" }
$MsiAbs = (Resolve-Path $MsiPath).Path
if (-not $InstallDir) { $InstallDir = Join-Path $root 'build\msi_regression_install' }
$installAbs = [IO.Path]::GetFullPath($InstallDir).TrimEnd('\')
if (Test-Path $installAbs) { Remove-Item $installAbs -Recurse -Force }
$isoAppData = Join-Path $root 'build\msi_regression_appdata'
$jniDir = Join-Path $root 'build\msi_regression_jnitest'
$workDir = Join-Path $root 'build\msi_regression_tmp'
$installLog = Join-Path $root 'build\msi_regression_install.log'
foreach ($d in @($isoAppData, $jniDir, $workDir)) { if (Test-Path $d) { Remove-Item $d -Recurse -Force } }
New-Item -ItemType Directory -Force $isoAppData, $jniDir, $workDir | Out-Null

function Get-ActiveSchemeGuid {
    $out = (powercfg /getactivescheme) -join ' '
    $m = [regex]::Match($out, '[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}')
    if (-not $m.Success) { throw "无法读取当前电源方案：$out" }
    return $m.Value.ToLower()
}
function Get-SubProcessorValue([string]$settingGuid) {
    $lines = @(powercfg /qh SCHEME_CURRENT SUB_PROCESSOR $settingGuid)
    $ac = (($lines | Select-String '当前交流电源设置索引' | Select-Object -First 1).Line -replace '.*:\s*','').Trim()
    $dc = (($lines | Select-String '当前直流电源设置索引' | Select-Object -First 1).Line -replace '.*:\s*','').Trim()
    return "$ac/$dc"
}
function Get-NputuneUninstallEntries {
    $res = @()
    foreach ($rootKey in @('HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall', 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall')) {
        if (-not (Test-Path $rootKey)) { continue }
        Get-ChildItem $rootKey -ErrorAction SilentlyContinue | ForEach-Object {
            $p = Get-ItemProperty $_.PSPath -ErrorAction SilentlyContinue
            if ($p -and $p.DisplayName -like '*NPUTune*') {
                $res += [pscustomobject]@{
                    ProductCode = $_.PSChildName; DisplayName = $p.DisplayName; DisplayVersion = $p.DisplayVersion
                    InstallLocation = $p.InstallLocation; UninstallString = $p.UninstallString
                }
            }
        }
    }
    return $res
}
function Stop-TestApp {
    $alive = Get-Process NPUTune -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith($installAbs, [StringComparison]::OrdinalIgnoreCase) }
    foreach ($p in $alive) { try { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue } catch {} }
}
function Restore-Scheme([string]$guid) {
    $cur = Get-ActiveSchemeGuid
    if ($cur -eq $guid) { return }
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
function Assert-JniOutput([string[]]$lines, [bool]$allowCpu) {
    $text = $lines -join "`n"
    $mustTrue = @('init_ok=true', 'snapshot_backend_real=true', 'snapshot_has_model=true', 'cmd_ok=true',
        'processor_cap_off=true', 'bad_rejected=true', 'smart_ok=true', 'target_5w_ok=true', 'bad_target_rejected=true', 'target_off_ok=true')
    foreach ($token in $mustTrue) {
        if ($text -notmatch [regex]::Escape($token)) { throw "JNI 冒烟缺少断言：$token`n$text" }
    }
    if ($text -notmatch 'hw_readonly=true') { throw "JNI 冒烟未确认 hardware_writable=false`n$text" }
    if ($text -notmatch 'shutdown=.*"ok":true') { throw "JNI shutdown 失败`n$text" }
    if (-not $allowCpu -and $text -notmatch 'model_runs_on_npu=true') {
        throw "JNI 冒烟未确认模型运行在 NPU（可加 -AllowCpuFallback 放宽）`n$text"
    }
    return ($text -match 'model_runs_on_npu=true')
}

$existing = Get-NputuneUninstallEntries
if ($existing.Count -gt 0) {
    $desc = ($existing | ForEach-Object { "$($_.DisplayName) $($_.DisplayVersion) @ $($_.InstallLocation)" }) -join '; '
    throw "检测到已安装的 NPUTune（$desc）。请先卸载（或手动移除）后再运行 MSI 回归，避免同版本 1638 冲突。"
}
if (Get-Process NPUTune -ErrorAction SilentlyContinue) { throw '检测到 NPUTune 正在运行，请先退出再运行 MSI 回归。' }

$cpuGuids = @(
    '893dee8e-2bef-41e0-89c6-b55d0929964c', # PROCTHROTTLEMIN
    'bc5038f7-23e0-4960-96da-33abaf5935ec', # PROCTHROTTLEMAX
    '0cc5b647-c1df-4637-891a-dec35c318583', # CPMINCORES
    'ea062031-0e34-4ff1-9b6d-eb1059334028', # CPMAXCORES
    'be337238-0d82-4146-a960-4f3749d470c7'  # PERFBOOSTMODE
)
function Get-CpuPrefsSnapshot {
    ($cpuGuids | ForEach-Object { "${_}=$(Get-SubProcessorValue $_)" }) -join ';'
}
function Restore-CpuPrefs([string]$scheme, [string]$snapshot) {
    # 兜底清理：用运行前的 5 项处理器快照写回，避免回归异常中断时把限制档留在系统里
    if (-not $scheme -or -not $snapshot) { return }
    foreach ($part in $snapshot.Split(';')) {
        $kv = $part.Split('=')
        if ($kv.Count -ne 2) { continue }
        $setting = $kv[0]
        $pair = $kv[1].Split('/')
        if ($pair.Count -ne 2) { continue }
        & powercfg /setacvalueindex $scheme SUB_PROCESSOR $setting $pair[0] *> $null
        & powercfg /setdcvalueindex $scheme SUB_PROCESSOR $setting $pair[1] *> $null
    }
    & powercfg /setactive $scheme *> $null
}
$beforeScheme = Get-ActiveSchemeGuid
$beforeCpuPrefs = Get-CpuPrefsSnapshot
$productCode = $null
$installed = $false
$exitCode = 0
try {
    Write-Host "==> [1/5] 静默安装 MSI 到隔离目录：$installAbs" -ForegroundColor Cyan
    $args = "/i `"$MsiAbs`" /qn /norestart /l*v `"$installLog`" INSTALLDIR=`"$installAbs`""
    $p = Start-Process msiexec.exe -ArgumentList $args -Wait -PassThru
    if ($p.ExitCode -ne 0) { throw "msiexec 安装失败，exit=$($p.ExitCode)（日志：$installLog）" }
    $installed = $true
    $entry = Get-NputuneUninstallEntries | Where-Object { $_.InstallLocation -and ($_.InstallLocation.TrimEnd('\') -ieq $installAbs) } | Select-Object -First 1
    if (-not $entry) { throw '安装后找不到对应的 NPUTune 卸载项' }
    $productCode = $entry.ProductCode
    $exe = Join-Path $installAbs 'NPUTune.exe'
    if (-not (Test-Path $exe)) { throw "缺少 $exe" }
    $ver = (Get-Item $exe).VersionInfo.ProductVersion
    if ($ver -ne $appVersion) { throw "安装版本应为 $appVersion，实际 $ver" }
    $appDir = Join-Path $installAbs 'app'
    $requiredDlls = @('nputune_core.dll', 'onnxruntime.dll', 'onnxruntime_providers_openvino.dll', 'onnxruntime_providers_shared.dll',
        'openvino.dll', 'openvino_intel_npu_plugin.dll', 'openvino_onnx_frontend.dll', 'openvino_ir_frontend.dll',
        'tbb12.dll', 'tbbbind_2_5.dll', 'tbbmalloc.dll', 'tbbmalloc_proxy.dll')
    foreach ($d in $requiredDlls) { if (-not (Test-Path (Join-Path $appDir $d))) { throw "安装目录缺少运行库 $d" } }
    foreach ($lic in @('LICENSE', 'ThirdPartyNotices.txt')) {
        if (-not (Test-Path (Join-Path $appDir "licenses\$lic"))) { throw "安装目录缺少第三方许可声明 licenses\$lic" }
    }
    if (-not (Test-Path (Join-Path $appDir 'nputune-app.jar'))) { throw '安装目录缺少 nputune-app.jar' }
    Write-Host "    版本=$ver · DLL=$($requiredDlls.Count) · 许可声明齐全" -ForegroundColor DarkGray

    Write-Host '==> [2/5] 隔离配置启动并等待 NPU 模型 + 功耗目标生效' -ForegroundColor Cyan
    $cfgDir = Join-Path $isoAppData 'NPUTune'
    New-Item -ItemType Directory -Force $cfgDir | Out-Null
    # 用 0.5 W 作为确定性软件目标：空闲也会触发超限降档，便于在 60 秒内稳定断言
    @{ minimize_to_tray = $false; sample_interval_ms = 500; power_target_w = 0.5; theme = 'dark'; autostart = $false } |
        ConvertTo-Json | Set-Content (Join-Path $cfgDir 'config.json') -Encoding UTF8
    $oldAppData = $env:APPDATA
    $oldCore = $env:NPUTUNE_CORE_DLL
    $oldOrt = $env:NPUTUNE_ORT_DLL
    try {
        $env:APPDATA = $isoAppData
        Remove-Item Env:NPUTUNE_CORE_DLL -ErrorAction SilentlyContinue
        Remove-Item Env:NPUTUNE_ORT_DLL -ErrorAction SilentlyContinue
        Start-Process -FilePath $exe | Out-Null
    } finally {
        $env:APPDATA = $oldAppData
        if ($oldCore) { $env:NPUTUNE_CORE_DLL = $oldCore }
        if ($oldOrt) { $env:NPUTUNE_ORT_DLL = $oldOrt }
    }
    $logPath = Join-Path $cfgDir 'logs\nputune.jsonl'
    $deadline = (Get-Date).AddSeconds(60)
    $hit = $null
    while ((Get-Date) -lt $deadline) {
        $samples = Read-JsonlSamples $logPath | Where-Object { $_.source -and $_.power_target_w -eq 0.5 }
        $hit = $samples | Where-Object { $_.source -match 'model\+power_target' -and $_.power_target_exceeded -eq $true } | Select-Object -Last 1
        if ($hit) { break }
        $alive = Get-Process NPUTune -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith($installAbs, [StringComparison]::OrdinalIgnoreCase) }
        if (-not $alive) { throw 'NPUTune 启动后提前退出；请查看隔离数据目录与日志。' }
        Start-Sleep -Milliseconds 500
    }
    if (-not $hit) {
        $tail = (Read-JsonlSamples $logPath | Select-Object -Last 2 | ConvertTo-Json -Depth 4)
        throw "60 秒内未观察到 source=model+power_target 且 power_target_exceeded=true 的采样。最后样本：`n$tail"
    }
    if ($hit.level -gt 4) { throw "超目标后未降档：level=$($hit.level)" }
    if ($hit.package_power_w -le 0.65) { throw "实测封装功耗异常低：$($hit.package_power_w)" }
    $overW = [math]::Round(([double]$hit.package_power_w - [double]$hit.power_target_w), 2)
    Write-Host "    source=$($hit.source) · level=$($hit.level) · 实测 $([math]::Round($hit.package_power_w,2)) W > 目标 0.5 W（超出 +$overW W）" -ForegroundColor DarkGray

    Write-Host '==> [3/5] 正常关闭窗口并确认处理器设置恢复且方案未被切换' -ForegroundColor Cyan
    # 日志里的首个采样可能早于窗口创建完成，轮询等待主窗口出现（最多 15 秒）
    $winProc = $null
    $winDeadline = (Get-Date).AddSeconds(15)
    while ((Get-Date) -lt $winDeadline) {
        $winProc = Get-Process NPUTune -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith($installAbs, [StringComparison]::OrdinalIgnoreCase) -and $_.MainWindowHandle -ne 0 -and $_.MainWindowTitle -like '*NPUTune*' } | Select-Object -First 1
        if ($winProc) { break }
        Start-Sleep -Milliseconds 300
    }
    if (-not $winProc) { throw '找不到已安装版 NPUTune 的主窗口' }
    [void]$winProc.CloseMainWindow()
    $deadline = (Get-Date).AddSeconds(12)
    while ((Get-Date) -lt $deadline) {
        $alive = Get-Process NPUTune -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith($installAbs, [StringComparison]::OrdinalIgnoreCase) }
        if (-not $alive) { break }
        Start-Sleep -Milliseconds 300
    }
    $alive = Get-Process NPUTune -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith($installAbs, [StringComparison]::OrdinalIgnoreCase) }
    if ($alive) { throw '点击关闭后进程未退出（检查 minimize_to_tray 配置是否生效）' }
    Start-Sleep -Milliseconds 800
    $afterScheme = Get-ActiveSchemeGuid
    if ($afterScheme -ne $beforeScheme) { throw "退出后活动电源方案发生变化：before=$beforeScheme after=$afterScheme" }
    $afterCpuPrefs = Get-CpuPrefsSnapshot
    if ($afterCpuPrefs -ne $beforeCpuPrefs) { throw "退出后处理器设置未恢复：`nbefore=$beforeCpuPrefs`nafter=$afterCpuPrefs" }
    if (Test-Path (Join-Path $cfgDir 'cpu_cap_backup.json')) { throw '退出后仍残留 cpu_cap_backup.json' }
    Write-Host "    进程已退出 · 电源方案未切换（$afterScheme）· 处理器 5 项已恢复" -ForegroundColor DarkGray

    Write-Host '==> [4/5] JNI 探针：验证安装目录运行时、NPU 设备与 set_power_target 命令' -ForegroundColor Cyan
    $jniOut = & "$jdkHome\bin\javac.exe" -encoding UTF-8 -cp (Join-Path $appDir 'nputune-app.jar') -d $jniDir (Join-Path $root 'scripts\JniSmoke.java') 2>&1
    if ($LASTEXITCODE -ne 0) { throw "JniSmoke 编译失败：`n$($jniOut -join "`n")" }
    $probeData = Join-Path $workDir 'jni_probe_data'
    New-Item -ItemType Directory -Force $probeData | Out-Null
    $oldCore = $env:NPUTUNE_CORE_DLL
    $oldOrt = $env:NPUTUNE_ORT_DLL
    try {
        Remove-Item Env:NPUTUNE_CORE_DLL -ErrorAction SilentlyContinue
        Remove-Item Env:NPUTUNE_ORT_DLL -ErrorAction SilentlyContinue
        $jniOut = & "$jdkHome\bin\java.exe" "-Dnputune.lib=$(Join-Path $appDir 'nputune_core.dll')" -cp "$(Join-Path $appDir 'nputune-app.jar');$jniDir" JniSmoke $probeData 2>&1
        $jniCode = $LASTEXITCODE
    } finally {
        if ($oldCore) { $env:NPUTUNE_CORE_DLL = $oldCore }
        if ($oldOrt) { $env:NPUTUNE_ORT_DLL = $oldOrt }
    }
    if ($jniCode -ne 0) { throw "JniSmoke 运行失败（exit=$jniCode）：`n$($jniOut -join "`n")" }
    $npu = Assert-JniOutput ($jniOut -join "`n" -split "`r?`n") ([bool]$AllowCpuFallback)
    Write-Host "    JNI 断言全过 · model_runs_on_npu=$npu" -ForegroundColor DarkGray
    Start-Sleep -Milliseconds 500
    $afterJniScheme = Get-ActiveSchemeGuid
    if ($afterJniScheme -ne $beforeScheme) { throw "JNI 退出后未恢复原电源方案：before=$beforeScheme after=$afterJniScheme" }

    Write-Host '==> [5/5] 卸载并确认清理干净' -ForegroundColor Cyan
    if ($KeepInstalled) {
        Write-Host '    -KeepInstalled：保留测试安装，跳过卸载。' -ForegroundColor Yellow
    } else {
        $u = Start-Process msiexec.exe -ArgumentList "/x $productCode /qn /norestart" -Wait -PassThru
        if ($u.ExitCode -ne 0) { throw "msiexec 卸载失败，exit=$($u.ExitCode)" }
        Start-Sleep -Milliseconds 800
        if ((Test-Path $installAbs) -and (Get-ChildItem $installAbs -Recurse -File -ErrorAction SilentlyContinue)) {
            throw "卸载后安装目录仍有文件：$installAbs"
        }
        if ((Get-NputuneUninstallEntries | Where-Object { $_.ProductCode -eq $productCode })) { throw '卸载后注册表卸载项仍存在' }
        $installed = $false
        Write-Host '    安装目录与卸载项已清理。' -ForegroundColor DarkGray
    }
    Write-Host 'PASS: MSI 安装、NPU 运行时、功耗目标、退出恢复、JNI 探针与卸载回归全部通过。' -ForegroundColor Green
} catch {
    Write-Host "FAIL: $($_.Exception.Message)" -ForegroundColor Red
    $exitCode = 1
} finally {
    Stop-TestApp
    if ($exitCode -ne 0) {
        # 回归失败或中途中断时务必把处理器 5 项写回基线，不能留下限频残留
        try { Restore-CpuPrefs $beforeScheme $beforeCpuPrefs } catch {}
    }
    if ($installed -and -not $KeepInstalled) {
        try {
            if (-not $productCode) {
                $e = Get-NputuneUninstallEntries | Where-Object { $_.InstallLocation -and ($_.InstallLocation.TrimEnd('\') -ieq $installAbs) } | Select-Object -First 1
                if ($e) { $productCode = $e.ProductCode }
            }
            if ($productCode) { Start-Process msiexec.exe -ArgumentList "/x $productCode /qn /norestart" -Wait -PassThru | Out-Null }
        } catch {}
    }
    if (-not $KeepInstalled -and (Test-Path $installAbs)) { Remove-Item $installAbs -Recurse -Force -ErrorAction SilentlyContinue }
    foreach ($d in @($isoAppData, $jniDir, $workDir)) { if (Test-Path $d) { Remove-Item $d -Recurse -Force -ErrorAction SilentlyContinue } }
    try { Restore-Scheme $beforeScheme } catch {}
}
exit $exitCode

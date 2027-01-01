# 一键回归入口：Rust 核心测试 -> 真机 NPU 推理 -> JNI 冒烟 -> MSI 自动化验证。
# 用法示例：
#   pwsh -File scripts\run-regression.ps1 -Rebuild
#   pwsh -File scripts\run-regression.ps1 -SkipMsi
#   pwsh -File scripts\run-regression.ps1 -AllowCpuFallback -SkipMsi
param(
    [switch]$SkipCore,
    [switch]$SkipNpu,
    [switch]$SkipJni,
    [switch]$SkipMsi,
    [switch]$Rebuild,
    [switch]$AllowCpuFallback,
    [switch]$KeepMsiInstall,
    [string]$MsiPath = ''
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$tools = if ($env:NPUTUNE_TOOLS) { $env:NPUTUNE_TOOLS } else { "$env:USERPROFILE\DoubaoWork\tools" }
$rustBin = if ($env:RUST_BIN) { $env:RUST_BIN } else { "$env:USERPROFILE\.rustup\toolchains\stable-x86_64-pc-windows-gnu\bin" }
$mingwBin = if ($env:MINGW_BIN) { $env:MINGW_BIN } else { "$tools\winlibs_mgw\mingw64\bin" }
$jdkHome = if ($env:JDK21_HOME) { $env:JDK21_HOME } elseif (Test-Path "$tools\jdk21\jdk-21.0.13.1+2") { "$tools\jdk21\jdk-21.0.13.1+2" } else { throw '找不到 JDK 21（设置 JDK21_HOME）' }
$env:Path = "$rustBin;$mingwBin;$env:Path"

$runtime = $null
foreach ($c in @($env:ORT_RUNTIME_DIR, (Join-Path $root 'build\ort_npu_runtime'))) {
    if ($c -and (Test-Path (Join-Path $c 'onnxruntime.dll'))) { $runtime = (Resolve-Path $c).Path; break }
}
if ($runtime) { $env:NPUTUNE_ORT_DLL = Join-Path $runtime 'onnxruntime.dll' }

function Get-ActiveSchemeGuid {
    $out = (powercfg /getactivescheme) -join ' '
    $m = [regex]::Match($out, '[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}')
    if (-not $m.Success) { throw "无法读取电源方案：$out" }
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

$results = [System.Collections.Generic.List[object]]::new()
function Add-Result([string]$name, [string]$status, [string]$detail) {
    $color = if ($status -eq 'PASS') { 'Green' } elseif ($status -eq 'SKIP') { 'Yellow' } else { 'Red' }
    Write-Host ("[{0}] {1} — {2}" -f $status, $name, $detail) -ForegroundColor $color
    $results.Add([pscustomobject]@{ Step = $name; Status = $status; Detail = $detail })
}

# 需要最新 DLL/JAR/MSI 时先构建（测试在下面单独执行）
$jar = Join-Path $root 'app\build\libs\nputune-app.jar'
$coreDll = Join-Path $root 'rust\target\release\nputune_core.dll'
$needBuildForJni = (-not $SkipJni) -and ((-not (Test-Path $jar)) -or (-not (Test-Path $coreDll)) -or ([string]$MsiPath -and -not (Test-Path $MsiPath)))
if ($Rebuild -or $needBuildForJni) {
    Write-Host '==> 构建最新 release（scripts\build.ps1 -SkipTests）' -ForegroundColor Cyan
    & pwsh -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'build.ps1') -SkipTests
    if ($LASTEXITCODE -ne 0) { throw '构建失败，终止回归。' }
    if ($runtime) { $env:NPUTUNE_ORT_DLL = Join-Path $runtime 'onnxruntime.dll' }
}

# 1) Rust 核心测试
if (-not $SkipCore) {
    try {
        if (-not $runtime) {
            Write-Host '提示：未找到 build\ort_npu_runtime，核心测试中的模型用例可能自动回退或跳过。' -ForegroundColor Yellow
        }
        Write-Host '==> [1/4] cargo test --release' -ForegroundColor Cyan
        Push-Location (Join-Path $root 'rust')
        try {
            $out = & cargo test --release 2>&1
            $code = $LASTEXITCODE
        } finally { Pop-Location }
        $out | Select-Object -Last 12 | ForEach-Object { Write-Host $_ }
        if ($code -ne 0) { throw "cargo test 失败（exit=$code）" }
        $summary = ($out | Select-String -Pattern 'test result: ok\. [1-9]\d* passed' | Select-Object -Last 1).Line.Trim()
        Add-Result 'Rust 核心测试' 'PASS' $summary
    } catch { Add-Result 'Rust 核心测试' 'FAIL' $_.Exception.Message }
} else { Add-Result 'Rust 核心测试' 'SKIP' '-SkipCore' }

# 2) NPU 推理回归
if (-not $SkipNpu) {
    try {
        & pwsh -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'test-npu.ps1') -AllowCpuFallback:$AllowCpuFallback
        if ($LASTEXITCODE -ne 0) { throw "test-npu.ps1 exit=$LASTEXITCODE" }
        Add-Result 'NPU 推理回归' 'PASS' 'GRU 在 Intel NPU / OpenVINO EP 上完成前向'
    } catch { Add-Result 'NPU 推理回归' 'FAIL' $_.Exception.Message }
} else { Add-Result 'NPU 推理回归' 'SKIP' '-SkipNpu' }

# 3) JNI 冒烟
if (-not $SkipJni) {
    $before = Get-ActiveSchemeGuid
    try {
        if (-not (Test-Path $jar) -or -not (Test-Path $coreDll)) { throw '缺少 nputune-app.jar 或 nputune_core.dll（运行 -Rebuild）' }
        if (-not $runtime) { throw '找不到 OpenVINO NPU 运行库（build\ort_npu_runtime 或 ORT_RUNTIME_DIR）' }
        Write-Host '==> [3/4] JNI 冒烟（真实 DLL + NPU 运行库）' -ForegroundColor Cyan
        $jniDir = Join-Path $root 'build\regression_jnitest'
        $dataDir = Join-Path $root 'build\regression_jni_data'
        foreach ($d in @($jniDir, $dataDir)) { if (Test-Path $d) { Remove-Item $d -Recurse -Force } }
        New-Item -ItemType Directory -Force $jniDir, $dataDir | Out-Null
        $jc = & "$jdkHome\bin\javac.exe" -encoding UTF-8 -cp $jar -d $jniDir (Join-Path $root 'scripts\JniSmoke.java') 2>&1
        if ($LASTEXITCODE -ne 0) { throw "JniSmoke 编译失败：`n$($jc -join "`n")" }
        $env:NPUTUNE_CORE_DLL = $coreDll
        $env:NPUTUNE_ORT_DLL = Join-Path $runtime 'onnxruntime.dll'
        $jo = & "$jdkHome\bin\java.exe" "-Dnputune.lib=$coreDll" -cp "$jar;$jniDir" JniSmoke $dataDir 2>&1
        $jcode = $LASTEXITCODE
        if ($jcode -ne 0) { throw "JniSmoke 退出码 $jcode`n$($jo -join "`n")" }
        $text = $jo -join "`n"
        $mustTrue = @('init_ok=true', 'snapshot_backend_real=true', 'snapshot_has_model=true', 'cmd_ok=true',
            'processor_cap_off=true', 'bad_rejected=true', 'smart_ok=true', 'target_5w_ok=true', 'bad_target_rejected=true', 'target_off_ok=true')
        foreach ($token in $mustTrue) { if ($text -notmatch [regex]::Escape($token)) { throw "缺少断言 $token`n$text" } }
        if ($text -notmatch 'hw_readonly=true') { throw "未确认 hardware_writable=false`n$text" }
        if ($text -notmatch 'shutdown=.*"ok":true') { throw "shutdown 未返回 ok`n$text" }
        $npu = $text -match 'model_runs_on_npu=true'
        if (-not $AllowCpuFallback -and -not $npu) { throw "模型未运行在 NPU：`n$text" }
        Start-Sleep -Milliseconds 500
        $after = Get-ActiveSchemeGuid
        if ($after -ne $before) { throw "JNI 退出后电源方案未恢复：before=$before after=$after" }
        Add-Result 'JNI 冒烟' 'PASS' "NPU=$npu · 功耗目标命令与退出恢复通过"
    } catch {
        Add-Result 'JNI 冒烟' 'FAIL' $_.Exception.Message
        try { Restore-Scheme $before } catch {}
    }
} else { Add-Result 'JNI 冒烟' 'SKIP' '-SkipJni' }

# 4) MSI 回归
if (-not $SkipMsi) {
    try {
        $msiArgs = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', (Join-Path $PSScriptRoot 'test-msi.ps1'))
        if ($MsiPath) { $msiArgs += @('-MsiPath', $MsiPath) }
        if ($AllowCpuFallback) { $msiArgs += '-AllowCpuFallback' }
        if ($KeepMsiInstall) { $msiArgs += '-KeepInstalled' }
        & pwsh @msiArgs
        if ($LASTEXITCODE -ne 0) { throw "test-msi.ps1 exit=$LASTEXITCODE" }
        Add-Result 'MSI 自动化回归' 'PASS' '安装→启动→目标生效→退出恢复→JNI→卸载 全通过'
    } catch { Add-Result 'MSI 自动化回归' 'FAIL' $_.Exception.Message }
} else { Add-Result 'MSI 自动化回归' 'SKIP' '-SkipMsi' }

Write-Host ''
Write-Host '========== 回归汇总 ==========' -ForegroundColor Cyan
$results | Format-Table -AutoSize
$failed = @($results | Where-Object { $_.Status -eq 'FAIL' }).Count
if ($failed -gt 0) {
    Write-Host "FAILED: $failed 项失败" -ForegroundColor Red
    exit 1
}
Write-Host 'ALL PASS' -ForegroundColor Green
exit 0

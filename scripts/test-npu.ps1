# 真机 NPU 推理回归：显式运行被默认测试忽略的 gru_really_runs_on_intel_npu。
# 要求：Windows x64 + Intel NPU + ONNX Runtime 1.24.1 OpenVINO EP 运行库。
# 运行库优先取环境变量 ORT_RUNTIME_DIR，其次仓库 build\ort_npu_runtime。
param(
    [switch]$AllowCpuFallback
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$tools = if ($env:NPUTUNE_TOOLS) { $env:NPUTUNE_TOOLS } else { "$env:USERPROFILE\DoubaoWork\tools" }
$rustBin = if ($env:RUST_BIN) { $env:RUST_BIN } else { "$env:USERPROFILE\.rustup\toolchains\stable-x86_64-pc-windows-gnu\bin" }
$mingwBin = if ($env:MINGW_BIN) { $env:MINGW_BIN } else { "$tools\winlibs_mgw\mingw64\bin" }
$env:Path = "$rustBin;$mingwBin;$env:Path"

function Resolve-RuntimeDir {
    $candidates = @()
    if ($env:ORT_RUNTIME_DIR) { $candidates += $env:ORT_RUNTIME_DIR }
    $candidates += (Join-Path $root 'build\ort_npu_runtime')
    foreach ($c in $candidates) {
        if ($c -and (Test-Path (Join-Path $c 'onnxruntime.dll'))) { return (Resolve-Path $c).Path }
    }
    return $null
}

$runtime = Resolve-RuntimeDir
if (-not $runtime) {
    if ($AllowCpuFallback) {
        Write-Host '[SKIP] 未找到 OpenVINO NPU 运行库（build\ort_npu_runtime 或 ORT_RUNTIME_DIR），已按 -AllowCpuFallback 跳过 NPU 强断言。' -ForegroundColor Yellow
        exit 0
    }
    throw '找不到 OpenVINO NPU 运行库：请把精简运行库放到 build\ort_npu_runtime 或设置 ORT_RUNTIME_DIR。'
}
$requiredFiles = @(
    'onnxruntime.dll', 'onnxruntime_providers_openvino.dll', 'onnxruntime_providers_shared.dll',
    'openvino.dll', 'openvino_intel_npu_plugin.dll', 'openvino_onnx_frontend.dll', 'openvino_ir_frontend.dll',
    'tbb12.dll', 'tbbbind_2_5.dll', 'tbbmalloc.dll', 'tbbmalloc_proxy.dll'
)
foreach ($f in $requiredFiles) {
    if (-not (Test-Path (Join-Path $runtime $f))) {
        throw "NPU 运行库缺少 $f（目录：$runtime）。若该目录来自旧版 ort_nuget，请换成 Intel.ML.OnnxRuntime.OpenVino 1.24.1 的 runtime。"
    }
}
$env:NPUTUNE_ORT_DLL = Join-Path $runtime 'onnxruntime.dll'

Write-Host "==> NPU 推理回归（ORT：$runtime）" -ForegroundColor Cyan
Push-Location (Join-Path $root 'rust')
try {
    $output = & cargo test --release gru_really_runs_on_intel_npu -- --ignored --nocapture 2>&1
    $code = $LASTEXITCODE
    $output | Select-Object -Last 18 | ForEach-Object { Write-Host $_ }
} finally {
    Pop-Location
}
$text = ($output -join "`n")
if ($code -ne 0) {
    if ($AllowCpuFallback -and $text -match '未运行在 NPU 上|找不到 onnxruntime\.dll') {
        Write-Host '[SKIP] 当前机器/会话未使用 NPU，已按 -AllowCpuFallback 跳过。' -ForegroundColor Yellow
        exit 0
    }
    throw "NPU 推理回归失败（cargo exit=$code）"
}
if ($text -notmatch 'PolicyModel device = NPU' -or $text -notmatch 'OpenVINO NPU') {
    if ($AllowCpuFallback) {
        Write-Host '[SKIP] 设备未落到 NPU，已按 -AllowCpuFallback 跳过。' -ForegroundColor Yellow
        exit 0
    }
    throw '模型没有运行在 NPU 上，请检查 Intel NPU 驱动与 OpenVINO NPU 插件。'
}
if ($text -notmatch 'test result: ok\. 1 passed') {
    throw '未看到 NPU 测试通过输出。'
}
Write-Host 'PASS: GRU 前向与概率归一化在 Intel NPU（OpenVINO EP）上完成。' -ForegroundColor Green

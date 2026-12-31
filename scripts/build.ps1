# NPUTune 一键构建脚本（Windows x64）
# 用法:  pwsh -File scripts\build.ps1 [-SkipTests] [-AppImageOnly]
#
# 依赖工具（可用环境变量覆盖路径）：
#   JDK21_HOME       JDK 21（含 jpackage/jlink）        默认 tools\jdk21\jdk-21.0.13.1+2
#   RUST_BIN         Rust GNU 工具链 bin 目录            默认 ~/.rustup/toolchains/stable-x86_64-pc-windows-gnu/bin
#   MINGW_BIN        MinGW-w64 bin（dlltool 等）         默认 tools\winlibs_mgw\mingw64\bin
#   ORT_RUNTIME_DIR  ONNX Runtime 1.24 + OpenVINO NPU 运行库目录（整套 DLL）
#                    默认 build\ort_npu_runtime（精简 40 MB）；回退 tools\ort_nuget（仅 CPU）
#   ORT_DLL          可单独覆盖 onnxruntime.dll 路径（测试与加载用）
#   GRADLE_BAT       Gradle 9.x 可执行文件               默认 tools\gradle-9.9.4\bin\gradle.bat
#   WIX_HOME         WiX 3.14 工具目录（打包 MSI 需要）  默认 tools\wix314
param(
    [switch]$SkipTests,
    [switch]$AppImageOnly
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$cargoToml = Get-Content "$root\rust\crates\nputune-core\Cargo.toml" -Raw
if ($cargoToml -notmatch '(?m)^version\s*=\s*"([^"]+)"') { throw '无法从 Cargo.toml 读取版本号' }
$appVersion = $Matches[1]
# 本地工具目录（可设 NPUTUNE_TOOLS 覆盖）；各工具亦可用下方独立环境变量指向任意位置
$tools = if ($env:NPUTUNE_TOOLS) { $env:NPUTUNE_TOOLS } else { "$env:USERPROFILE\DoubaoWork\tools" }

function Resolve-First([string]$envName, [string[]]$candidates) {
    $v = [Environment]::GetEnvironmentVariable($envName)
    if ($v) { return $v }
    foreach ($c in $candidates) { if ($c -and (Test-Path $c)) { return $c } }
    throw "找不到 $envName，请设置环境变量或放到默认路径"
}

$jdkHome = Resolve-First 'JDK21_HOME' @("$tools\jdk21\jdk-21.0.13.1+2", 'C:\Program Files\Java\jdk-21')
$rustBin = Resolve-First 'RUST_BIN' @("$env:USERPROFILE\.rustup\toolchains\stable-x86_64-pc-windows-gnu\bin")
$mingwBin = Resolve-First 'MINGW_BIN' @("$tools\winlibs_mgw\mingw64\bin")
$ortRuntimeDir = if ($env:ORT_RUNTIME_DIR) { $env:ORT_RUNTIME_DIR } elseif (Test-Path "$root\build\ort_npu_runtime\onnxruntime.dll") { "$root\build\ort_npu_runtime" } else { "$tools\ort_nuget\runtimes\win-x64\native" }
$ortDll = Resolve-First 'ORT_DLL' @("$ortRuntimeDir\onnxruntime.dll", "$tools\ort_nuget\runtimes\win-x64\native\onnxruntime.dll")
$gradleBat = Resolve-First 'GRADLE_BAT' @("$tools\gradle-9.9.4\bin\gradle.bat")
$wixHome = if ($env:WIX_HOME) { $env:WIX_HOME } else { "$tools\wix314" }

$jdkBin = "$jdkHome\bin"
$env:Path = "$jdkBin;$rustBin;$mingwBin;$wixHome;$env:Path"
$env:JAVA_HOME = $jdkHome
$env:NPUTUNE_ORT_DLL = $ortDll

Write-Host "==> [1/5] Rust 测试与 release 构建" -ForegroundColor Cyan
Push-Location "$root\rust"
try {
    if (-not $SkipTests) {
        cargo test --release
        if ($LASTEXITCODE -ne 0) { throw "cargo test 失败" }
    }
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build 失败" }
} finally { Pop-Location }

Write-Host "==> [2/5] 图标与 Kotlin 前端 fatJar" -ForegroundColor Cyan
if (-not (Test-Path "$root\app\src\main\resources\nputune.ico")) { & "$root\scripts\make_icon.ps1" }
if (-not (Test-Path "$root\app\src\main\resources\nputune.ico")) { throw "缺少 nputune.ico" }
Push-Location "$root\app"
try {
    & $gradleBat clean fatJar --no-daemon --console=plain
    if ($LASTEXITCODE -ne 0) { throw "Gradle fatJar 失败" }
} finally { Pop-Location }

Write-Host "==> [3/5] 汇总安装输入" -ForegroundColor Cyan
$inputDir = "$root\dist\appinput"
if (Test-Path $inputDir) { Remove-Item $inputDir -Recurse -Force }
New-Item -ItemType Directory -Force -Path $inputDir | Out-Null
Copy-Item "$root\app\build\libs\nputune-app.jar" "$inputDir\nputune-app.jar"
Copy-Item "$root\rust\target\release\nputune_core.dll" "$inputDir\nputune_core.dll"
# 整套运行库（onnxruntime + OpenVINO NPU 插件 + 依赖）一起进安装包；模型启动时优先 OpenVINO NPU，失败才回退 CPU
$ortDirOfDll = Split-Path -Parent $ortDll
$isNpuRuntime = Test-Path (Join-Path $ortDirOfDll 'onnxruntime_providers_openvino.dll')
if ($isNpuRuntime) {
    Get-ChildItem $ortDirOfDll -Filter '*.dll' | Copy-Item -Destination $inputDir -Force
} else {
    Copy-Item $ortDll "$inputDir\onnxruntime.dll"
    Write-Host '警告：ORT_RUNTIME_DIR 不含 OpenVINO 插件，本次构建只能 CPU 推理' -ForegroundColor Yellow
}
$licSrc = "$root\docs\third-party\onnxruntime-openvino"
if (Test-Path $licSrc) {
    $licDst = "$inputDir\licenses"
    New-Item -ItemType Directory -Force -Path $licDst | Out-Null
    Copy-Item "$licSrc\LICENSE", "$licSrc\ThirdPartyNotices.txt" -Destination $licDst -Force
}

$common = @(
    '--name', 'NPUTune', '--app-version', $appVersion, '--vendor', 'axiuci',
    '--description', 'NPUTune - Intel NPU power panel',
    '--input', $inputDir, '--main-jar', 'nputune-app.jar', '--main-class', 'com.nputune.MainKt',
    '--icon', "$root\app\src\main\resources\nputune.ico",
    '--java-options', '-Dfile.encoding=UTF-8', '--java-options', '-Xmx256m',
    '--add-modules', 'java.base,java.desktop,java.logging,java.xml,java.prefs,java.naming,jdk.unsupported,jdk.crypto.ec,jdk.zipfs'
)

Write-Host "==> [4/5] jpackage app-image" -ForegroundColor Cyan
$imgOut = "$root\dist\app-image"
if (Test-Path $imgOut) { Remove-Item $imgOut -Recurse -Force }
& "$jdkBin\jpackage.exe" @common --type app-image --dest $imgOut
if ($LASTEXITCODE -ne 0) { throw "jpackage app-image 失败" }
Write-Host "app-image: $imgOut\NPUTune\NPUTune.exe"

if (-not $AppImageOnly) {
    Write-Host "==> [5/5] jpackage + WiX 生成 MSI" -ForegroundColor Cyan
    foreach ($f in @('candle.exe', 'light.exe')) {
        if (-not (Test-Path "$wixHome\$f")) { throw "缺少 WiX 工具 $wixHome\$f（设置 WIX_HOME）" }
    }
    $tmp = "$root\dist\jp-temp"
    if (Test-Path $tmp) { Remove-Item $tmp -Recurse -Force }
    Get-ChildItem "$root\dist" -Filter '*.msi' -ErrorAction SilentlyContinue | Remove-Item -Force
    & "$jdkBin\jpackage.exe" @common --type msi --dest "$root\dist" --temp $tmp `
        --about-url 'https://github.com/axiuci25-lang/NPUTune' `
        --win-dir-chooser --win-menu --win-menu-group NPUTune --win-shortcut --win-per-user-install `
        --win-upgrade-uuid '3f6a2c9e-8e1c-4c0a-9c2b-7a5f1d8e9b21'
    if ($LASTEXITCODE -ne 0) { throw "jpackage msi 失败" }
    Get-ChildItem "$root\dist" -Filter '*.msi' | ForEach-Object { Write-Host ("MSI: {0} ({1:N1} MB)" -f $_.FullName, ($_.Length / 1MB)) }
}
Write-Host "完成。" -ForegroundColor Green
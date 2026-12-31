<div align="center">

# ⚡ NPUTune

**Windows 上的 Intel NPU 功耗面板 · 小模型智能调档 · Rust 核心 + Miuix 界面**

[![License: MITNC](https://img.shields.io/badge/License-MITNC--1.0-blue.svg)](LICENSE)
![Platform](https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-0078D4?logo=windows)
![Rust](https://img.shields.io/badge/Rust-core-B7410E?logo=rust&logoColor=white)
![Kotlin](https://img.shields.io/badge/UI-Compose%20Multiplatform%20%2B%20Miuix-7F52FF?logo=kotlin&logoColor=white)
![Version](https://img.shields.io/badge/version-0.3.1-brightgreen)

实时监控 NPU 利用率 / CPU 封装功耗（RAPL Package）/ GPU 3D 与视频编解码引擎 / 温度，用 **在 Intel NPU 上运行的 ONNX 小型 GRU 策略模型**（ONNX Runtime OpenVINO EP）+ 6 类专项负载识别 + Rust 在线微调，在用户设定的区间与**精准瓦数目标（如 5.0 W）**内自动选择 1–5 档功耗策略，经 Windows 电源模式叠加层与进程 EcoQoS 落地。**单进程、无 Electron、无本地端口、数据全部保存在本机。**

</div>

---

## 📸 界面预览

<div align="center">
<table>
<tr>
<td width="50%"><img src="docs/screenshot.png" alt="实时总览" /></td>
<td width="50%"><img src="docs/screenshot-power.png" alt="功耗与档位（RAPL Package 四域拆分）" /></td>
</tr>
<tr>
<td align="center"><sub>实时总览 · 统计条 · 智能调节 · 当前生效策略 · 历史曲线</sub></td>
<td align="center"><sub>CPU 封装功耗与核心/核显/内存拆分（2 位小数）· 精准功耗目标（W）· 手动档位 · 区间/温度墙/性能下限</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/screenshot-model.png" alt="算法小模型" /></td>
<td width="50%"><img src="docs/screenshot-settings.png" alt="设置与插件" /></td>
</tr>
<tr>
<td align="center"><sub>ONNX GRU 运行在 Intel NPU（OpenVINO EP）· 在线微调 · 负载识别 · 概率/原因/贡献/决策历史 · 重置</sub></td>
<td align="center"><sub>托盘/主题/采样间隔（时间设置）· 数据后端 · 插件清单与告警</sub></td>
</tr>
</table>
</div>

> 截图为真机（Windows 11，150% DPI，真实后端）运行画面：界面采用 **CTFkit 最初版本（v1.8 经典 Miuix）**的设计语言 —— 纯黑背景、`#242424` 圆角卡片、白/浅灰文字与蓝色强调、彩色圆角徽标（PKG / P0 / P1 / DR）、居中标题顶栏与左侧 NavigationRail 导航。本机未运行 NPU 负载时 NPU 利用率显示 0%，NPU 专属功耗/频率无公开读数显示 N/A。

## ✨ 核心特性

- **📊 实时总览**：NPU 利用率、CPU 封装功耗（RAPL Package，与 LibreHardwareMonitor 的 CPU Package 同源）、GPU 3D / 视频编解码引擎利用率、系统热区温度、CPU 利用率、电池/接电状态，默认每 3 秒采样并刷新（采样间隔可调 0.5–300 秒，支持预设与自定义秒数）；统计条在窄窗口自动变为 2×2 网格。
- **⚡ 正确的功耗口径与精准读数**：直接把 PDH `Energy Meter` 暴露的 RAPL 域拆成 **CPU 封装 Package / CPU 核心 PP0 / 核显·非核心 PP1 / 内存 DRAM** 四项展示，不再把 DRAM 误当封装功耗；原始 mW 读数换算后界面统一显示 **2 位小数（0.01 W）**，无需内核驱动即可读取。
- **🎯 精准功耗目标（W）**：在「功耗」页输入目标瓦数（支持 0.1 W 步进与 5 / 8 / 15 / 25 W 预设，范围 0.5–45.0 W，0 关闭）。实测 RAPL 封装功耗超过目标 0.15 W 容差即自动降档并告警，目标与超限状态写入日志与总览策略卡。**诚实说明：Intel NPU 驱动的 Level Zero 功率域只读（`canControl=0`，`zesPowerSetLimits` 返回 unsupported），Windows 也没有公开 NPU 硬功耗上限接口，因此 5 W 等目标是软件策略目标而非硬件寄存器限幅**；极端 NPU 满载时实际读数仍可能高于目标，面板如实显示实测 W，不伪造结果。
- **🎚 5 档功耗控制**：1 极省电 → 2 省电 → 3 均衡 → 4 性能 → 5 满血。
  - **智能模式**：ONNX GRU 小模型根据 6 类负载识别（空闲 / 轻办公 / NPU 推理 / 视频编解码 / 游戏图形 / 编译渲染）、温度、供电状态与用户偏好自动选档（均衡倾向），输出永远不越过你设定的区间。
  - **手动模式**：「功耗」页点击任意档位立即切到手动并生效，同时把这次选择作为个性化反馈样本交给在线模型。
- **🧠 小模型运行在 NPU + 在线学习**：随包内置 6.3 KB 的 GRU 骨干（14 维特征 → 16 维隐状态）+ Rust 实现的策略头；运行时只微调最后一层（SGD），**手动纠正是强标签立即学习**（1.5× 学习率 / 权重 1.5，写入经验回放并开启 20 个周期定向学习），**自动决策只作弱反馈**（权重 0.25，手动后升至 0.45）；权重持久化到本地，可一键重置回离线初值。模型优先经 **ONNX Runtime OpenVINO Execution Provider 编译到 Intel NPU（AI Boost，device_type=NPU）**，实测模型页显示「执行设备：NPU · OpenVINO NPU 插件（AI Boost）」；只有运行库缺少 NPU 插件或驱动不可用时才回退 CPU 单线程并如实标注。模型不可用/预热期自动回退规则启发式并告警。
- **🔍 可解释性**：模型页展示 5 档概率、文字决策原因、Top-6 输入特征贡献（权重差 × 特征值）、当前负载类型与 4 路信号、最近 24 次决策历史、微调前后参数漂移 ‖ΔW‖ 与 Loss 起始→当前变化。
- **🛡 安全护栏**：温度墙硬保护（默认 80 °C，触顶强制 1 档并告警）、有负载时性能下限（默认 3 档）、智能区间夹紧、异常自动回退。
- **🖥 电源子设置保护**：为承载 Windows 电源模式叠加层临时切到“平衡”方案时，会把当前方案的白名单子设置（显示/视频 9 项、睡眠 10 项、处理器 95 项、硬盘 10 项、电池 4 项、PCIe 1 项、电源按钮/机盖 6 项）全部复制到平衡方案（本机实测 135 项），退出切回原方案后写回平衡方案全部原始值；复制与恢复均写入 JSONL 日志。启动、切换档位与退出都不会改变屏幕亮度、睡眠/关盘时间或处理器电源策略。
- **🖥 系统托盘常驻**：关闭窗口默认最小化到托盘，可在设置改为直接退出；支持开机自启（`HKCU\...\Run`，无需管理员）；退出时**自动恢复**原始电源方案与叠加层。
- **🎨 Miuix 界面**：Compose Multiplatform + `top.yukonga.miuix.kmp`（Miuix 的 Switch / Slider / RangeSlider 等组件），界面语言对齐 **CTFkit 最初版本（v1.8）**：纯黑背景 + 深灰圆角卡片 + 彩色圆角徽标、居中标题顶栏 + 左侧四页导航（总览 / 功耗 / 模型 / 设置）、深色 / 浅色主题（可跟随系统）。
- **🧩 通用插件框架**：统一清单（manifest）+ 生命周期（`tick` / `feedback` / `stop` / `command`）；首个插件 `npu.power`，在「设置 → 插件」卡片中展示能力与可控旋钮。
- **📝 本地 JSONL 日志**：可选记录每次采样与决策（5 MB 轮转），面板内可查看最近日志与告警。
- **📦 精简分发**：`jlink` 裁剪 JVM 运行时（75 MB），jpackage + WiX 生成 MSI 安装包（约 102 MB），支持自定义安装目录、每用户安装、开始菜单与桌面快捷方式。

## 📥 安装与运行

1. 到 [Releases](../../releases/latest) 下载 **`NPUTune-0.3.1.msi`**。
2. 双击安装（按用户安装，无需管理员权限；安装向导中可**自选安装目录**），自动创建开始菜单与桌面快捷方式。
3. 从开始菜单或桌面启动 **NPUTune**，窗口打开后即可看到实时数据；关闭窗口默认收进托盘，右键托盘图标可显示主面板或退出。

**系统要求**：Windows 10 / 11 x64。Intel Core Ultra（带 NPU）可获得完整体验；没有 NPU 的机器仍可读取 CPU / RAPL 功耗 / 温度（缺失项显示 N/A），也可在「设置 → 数据后端」切到 **模拟** 用合成负载演示智能调节。

> 卸载：Windows 设置 → 应用 → NPUTune → 卸载。卸载不会删除 `%APPDATA%\NPUTune\` 下的个人配置与日志，可手动清理。

## 🚀 快速上手

| 想做什么 | 在哪里操作 |
| --- | --- |
| 查看实时指标与当前策略 | 左侧栏「总览」：4 栏统计条、智能调节、当前生效策略、历史曲线 |
| 查看功耗拆分 | 左侧栏「功耗」：CPU 封装 Package / 核心 PP0 / 核显 PP1 / 内存 DRAM 四条进度条与大号读数 |
| 设定精准功耗目标（如 5 W） | 「功耗」页「精准功耗目标（W）」：点 5 / 8 / 15 / 25 W 预设或输入自定义瓦数并「应用目标」；超目标 0.15 W 即降档并告警，可随时「关闭目标」 |
| 手动选档 | 「功耗」页 5 个档位按钮（1 极省电 … 5 满血）；点击即切手动并立即生效 |
| 限定智能可调范围 | 「功耗」页「智能模式可调区间」双滑块（1–5 档） |
| 调温度墙 / 性能下限 | 「功耗」页对应滑块：温度墙 55–100 °C，性能下限 1–5 档 |
| 查看模型状态 / 解释 / 重置 | 左侧栏「模型」：GRU 状态、手动强/自动弱样本与更新、Loss/参数漂移、负载识别、5 档概率与原因、特征贡献、决策历史、重置按钮 |
| 托盘常驻 / 自启 / 主题 / 采样间隔 / 后端 / 告警 | 左侧栏「设置」 |
| 开关智能调整 | 「总览 → 智能调节」右上角开关；手动选档后可在「功耗 → 手动档位」右上角点「切回智能模式」 |

**档位如何落地？**

| 档位 | Windows 电源模式叠加层 | 说明 |
| --- | --- | --- |
| 1 / 2 | 最佳能效 | 同时降低 NPU 活跃进程能效（EcoQoS） |
| 3 | 平衡 | 默认均衡 |
| 4 / 5 | 最佳性能 | 放开性能 |

> ⚠️ **关于电源方案的实测说明**：Windows 的叠加层只在基础电源方案为「平衡」时生效。若你原本用的是「卓越性能」等方案，NPUTune 会在调档期间临时把基础方案切到「平衡」来承载叠加层，并把当前方案的显示/睡眠/处理器/硬盘/电池/PCIe/按钮子设置复制过去，退出时自动恢复原方案并写回平衡方案原始子设置（即使原方案被系统删掉也会用模板重建）。面板上有明确提示，复制/恢复记录写入日志。
>
> 同时会对持有 NPU 活动实例的进程施加 EcoQoS，退出时恢复。

## 🧠 模型与策略

```mermaid
flowchart LR
    A[NPU / CPU / GPU 3D / 视频引擎<br/>封装功耗 / 温度 / 供电 / 电池<br/>区间 / 6 类负载识别] -->|14 维特征| B[ONNX GRU 骨干 · Intel NPU<br/>OpenVINO EP · hidden=16 · 6.3 KB]
    B -->|16 维隐特征| C[Rust 策略头<br/>16+14 → 5 线性 + softmax]
    D[14 维状态特征] --> C
    C --> E[1–5 档决策]
    E --> F[区间夹紧 · 功耗目标 · 温度墙 · 性能下限]
    F --> G[电源模式叠加层 + EcoQoS]
    H[手动档位 / 实际观测] -->|经验回放 · SGD| C
    I[模型异常/预热] --> J[规则启发式回退] --> F
```

- **NPU 推理**：ONNX Runtime 1.24.1 + OpenVINO EP（随包附带 11 个精简 DLL，约 40 MB：`onnxruntime.dll` / `onnxruntime_providers_openvino.dll` / `openvino.dll` / `openvino_intel_npu_plugin.dll` / TBB 等），启动时优先 `OpenVINO(device_type="NPU")` 编译 GRU；通过 Win32 `SetDllDirectoryW` 指向安装目录以保证插件与 TBB 依赖可加载，失败才回退 CPU 单线程。

- **离线预训练**（`python/make_model.py` + `train_offline.py`）：生成 GRU 骨干；用 6 类负载场景的合成状态样本 + 均衡倾向启发式训练最后一层（30 → 5），合成集准确率 84.9%，权重导出到 `assets/last_layer_init.json`。
- **在线微调**（`rust/.../model/mod.rs`）：只更新最后一层；手动纠正强标签立即 SGD（lr×1.5、权重 1.5）并进入 64 条经验回放，自动决策弱反馈权重 0.25（手动后 20 周期 0.45）；学习率默认 0.03。
- **负载识别**（`controller.rs`）：依据 NPU/CPU/GPU 3D/视频编解码利用率识别 6 类场景，规则目标：空闲→区间最低档、轻办公→2 档、视频编解码→3 档、游戏图形/编译渲染→至少 4 档、NPU 推理按负载与性能下限，再叠加非插电/低电量降档与温度墙保护。
- **来源透明**：快照 `source` 字段会标明当前决策来源：`model` / `heuristic` / `heuristic-no-model` / `warmup`。
- **隐私**：不联网、不上传；所有数据留在 `%APPDATA%\NPUTune\`。

## 🏗 架构

- **前端**：Kotlin + Compose Multiplatform 1.13 + Miuix 0.9.5（`miuix-ui-desktop` / `miuix-preference-desktop`），`SystemTray` 托盘，窗口自适应屏幕可用区域。
- **桥接**：JNI 同进程调用 `nputune_core.dll`（`nativeInit` / `nativeSnapshot` / `nativeCommand` / `nativeShutdown` / `nativeVersion`），没有 HTTP/WebSocket 服务。
- **核心**：Rust `nputune-core`（cdylib）—— 周期采样线程、配置持久化、通用插件框架、内置 `npu.power` 插件、Windows 真实后端 / 模拟后端、ONNX Runtime OpenVINO NPU 推理与软件功耗目标、在线微调。
- **打包**：Gradle fatJar（~70 MB）→ jlink 精简运行时（~75 MB）→ jpackage + WiX 3.14 → MSI（含 OpenVINO NPU 运行库约 120 MB）。

```
NPUTune/
├── app/                 Compose Multiplatform + Miuix 桌面前端
├── rust/crates/nputune-core/
│   ├── src/             engine / plugin / controller / model / backend(windows,mock) / jni_api
│   └── assets/          nputune_gru_h16.onnx · last_layer_init.json
├── python/              模型生成、离线预训练与压测负载（load_gen.py）
├── scripts/             build.ps1 · make_icon.ps1 · JniSmoke.java · run-regression.ps1 · test-npu.ps1 · test-msi.ps1 · stress-power-target.ps1
├── docs/                架构设计 · 测试与压测指南（testing.md）· Windows 接口调研 · 截图 · third-party/（ONNX Runtime OpenVINO 许可与第三方声明）
├── LICENSE              MITNC-1.0
└── README.md
```

更多细节见 [`docs/architecture.md`](docs/architecture.md)、[`docs/testing.md`](docs/testing.md) 与 [`docs/windows-telemetry.md`](docs/windows-telemetry.md)。

## 🔍 能读什么、能控什么（诚实披露）

| 能力 | 状态 | 来源 |
| --- | --- | --- |
| NPU 利用率 | ✅ 可读 | PDH `GPU Engine`：`engtype_neural`，或独立 NPU 适配器上的 `engtype_compute`（Core Ultra 256V 的 AI Boost 即此形式；按适配器是否带 3D 引擎区分，避免把核显/独显 compute 算进来），空闲无实例 → 0% |
| CPU 封装 / 核心 / 核显 / 内存功耗 | ✅ 可读 | PDH `Energy Meter`（RAPL，mW）：`rapl_package0_pkg` / `_pp0` / `_pp1` / `_dram`，按域后缀分类而非前缀 |
| 温度 | ✅ 可读（系统热区） | PDH `Thermal Zone Information`，并非 NPU 专用温度 |
| CPU 利用率 / 电池 / 接电 | ✅ 可读 | `GetSystemTimes` / `GetSystemPowerStatus` |
| GPU 3D / 视频编解码引擎利用率 | ✅ 可读 | 同 `GPU Engine` 的 `engtype_3D` 与 `engtype_VideoDecode/VideoEncode/VideoProcessing` 实例 |
| NPU 专用功耗、频率、温度 | ❌ 无公开接口 → 显示 N/A | 仅 Intel PMT 遥测，Windows 无公开协议；Level Zero Sysman 的能量计数器实测数值不可信（待机 0.04 W、重载仍 <0.2 W，与 RAPL 封装增量不符），不用于展示 |
| DRAM 功耗 | ✅ 可读（本机约 0.1–0.3 W） | 同 `Energy Meter` 的 `rapl_package0_dram` |
| 直写 NPU 硬功耗上限（如 5 W） | ❌ 无公开接口 | 本机实测 Level Zero 功率域 `defaultLimit=17000 mW / canControl=0`，`zesPowerSetLimits(5000)` 返回 unsupported（0x78000003）；频率域可写但改变频率不改变实测功耗/吞吐 |
| 软件功耗目标（0.5–45.0 W，0.1 W 步进） | ✅ 可用（软目标） | 实测 RAPL 封装功耗 > 目标 + 0.15 W 时降档并告警；通过电源模式叠加层 + EcoQoS 推动实际功耗向目标靠拢，不谎称硬限幅 |
| 可控旋钮 | ✅ | ① 电源模式叠加层（节能/平衡/性能）② NPU 活跃进程 EcoQoS ③ 软件功耗目标 |

## 🔧 从源码构建

**准备**（Windows x64）：

1. **Rust GNU 工具链**（`stable-x86_64-pc-windows-gnu`）+ **MinGW-w64**（提供 `dlltool.exe` 等）
2. **JDK 21**（含 `jpackage` / `jlink`）
3. **Gradle 9.9.4**（首次构建需联网拉取 Compose/Miuix 依赖）
4. **ONNX Runtime 1.24.1 OpenVINO EP win-x64 运行库**（NuGet 包 `Intel.ML.OnnxRuntime.OpenVino` 的 `runtimes/win-x64/native`；需要 `onnxruntime.dll`、`onnxruntime_providers_openvino.dll`、`onnxruntime_providers_shared.dll`、`openvino.dll`、`openvino_intel_npu_plugin.dll`、`openvino_onnx_frontend.dll`、`openvino_ir_frontend.dll`、`tbb12.dll`、`tbbbind_2_5.dll`、`tbbmalloc.dll`、`tbbmalloc_proxy.dll`，本仓库默认精简放在 `build/ort_npu_runtime/`）
5. **WiX 3.14**（`candle.exe` / `light.exe`，仅生成 MSI 时需要）

**一键构建**：

```powershell
pwsh -File scripts\build.ps1
```

可用环境变量覆盖工具路径：`JDK21_HOME`、`RUST_BIN`、`MINGW_BIN`、`ORT_RUNTIME_DIR`、`ORT_DLL`、`GRADLE_BAT`、`WIX_HOME`、`NPUTUNE_TOOLS`。脚本会依次执行：`cargo test --release` → `cargo build --release` → `gradle fatJar` → 汇总输入（复制整套 NPU 运行库 DLL）→ `jpackage app-image` → `jpackage msi`。

**产物**：

- `dist\app-image\NPUTune\NPUTune.exe`（免安装目录版）
- `dist\NPUTune-0.3.1.msi`（安装包）

**开发期直接跑**：把 `app\build\libs\nputune-app.jar`、`nputune_core.dll` 与整套 OpenVINO 运行库 DLL 放同一目录，设置 `NPUTUNE_ORT_DLL` 后 `java -jar nputune-app.jar`（或直接运行同目录的 `NPUTune.exe`）。

## ✅ 测试与验证

详细参数、覆盖点与本机基线见 [`docs/testing.md`](docs/testing.md)。常用入口：

```powershell
pwsh -NoProfile -File scripts\run-regression.ps1              # 核心 + NPU + JNI + MSI 一键回归
pwsh -NoProfile -File scripts\run-regression.ps1 -Rebuild     # 先重建 DLL/JAR/MSI 再全量回归
pwsh -NoProfile -File scripts\test-npu.ps1                    # 真机 NPU 推理回归
pwsh -NoProfile -File scripts\test-msi.ps1                    # MSI 安装→启动→目标生效→退出恢复→JNI→卸载
pwsh -NoProfile -File scripts\stress-power-target.ps1 -Mode npu -Seconds 60 -PowerTargetW 5
```

| 项目 | 结果（2026-12-31 真机复验） |
| --- | --- |
| `cargo test --release` | **23 passed, 0 failed, 2 ignored**：新增 `power_target_command_validates_persists_and_logs`、`sample_interval_setting_accepts_full_ui_range`、`engine_tests`（GPU Engine 实例解析/NPU 引擎判定）、`power_target_alert_cooldown_ignores_varying_readings`、`alert_cooldown_key_normalizes_varying_numbers`、`manifest_declares_software_power_target_and_power_subsets` 等 |
| `scripts\test-npu.ps1` | **通过**：`PolicyModel device = NPU · OpenVINO NPU 插件（AI Boost）`，GRU 在 NPU 上连续前向且概率归一化 |
| JNI 冒烟 `scripts\JniSmoke.java` | **通过**：`model_runs_on_npu=true`、`set_power_target 5.0` 接受、`hardware_writable=false`、非法目标拒绝、退出恢复 |
| `scripts\test-msi.ps1`（隔离安装 → 运行 → 卸载） | **通过**：安装 0.3.1、12 个 DLL 与许可声明；0.5 W 目标触发 `source=model+power_target`、`level=1`、实测 4.06 W；关闭后电源方案恢复；安装目录 JNI 探针全过；卸载清理干净 |
| `scripts\stress-power-target.ps1` 压测 | **通过**：CPU 15s（5 W 目标）avg 29.43 W / L1 / 超限 100%；NPU 10s avg 14.05 W、NPU 利用率均值 40.1%、负载分类 npu 19/24、L1；报告与原始样本在 `build\stress\run-*\` |
| 测试驱动修复 | ① 快照 `level.source` 补齐 `+power_target`（与日志一致）；② 本机 NPU 利用率改读独立适配器 `engtype_compute` 并把 `engine_key` 去掉 PID，多进程同引擎可正确累加；③ 告警冷却键归一化读数/档位数字，修复超限/高温告警因功率或温度数值每周期变化而绕过 30/60 秒冷却、每个采样周期重复刷屏；④ 插件清单补齐 `control:software_power_target`、`control:power_subsets` 与软件功耗目标旋钮 |
| MSI 最终包 | `dist\NPUTune-0.3.1.msi`（109.6 MB，114,972,376 字节，sha256 `41b591129e999b0ffcc9b97a4191f0b2175bcccb2e1eb6645bbc2e5887ab79c7`）；本机默认位置 `%LOCALAPPDATA%\NPUTune` 已装回最新构建（ProductVersion 0.3.1） |

> 5 W 是软件策略目标（超限降档并告警），不是硬件寄存器硬限幅；压测满载时封装功耗仍高于 5 W 属正常物理限制，报告如实展示。

## 📁 数据位置

| 文件 | 说明 |
| --- | --- |
| `%APPDATA%\NPUTune\config.json` | 用户设置（模式、档位、区间、温度墙、主题、托盘等） |
| `%APPDATA%\NPUTune\logs\nputune.jsonl` | 采样与决策日志（关闭「写入采样日志」即停写；5 MB 轮转 `.1`） |
| `%APPDATA%\NPUTune\model_last_layer.json` | 在线微调后的策略头权重（可「重置在线模型」） |
| `%APPDATA%\NPUTune\nputune_gru_h16.onnx` | 首次启动释放的 GRU 模型骨干 |

## 🧩 二次开发 / 新插件

1. 在 `rust/crates/nputune-core/src/plugin.rs` 实现 `Plugin` trait（清单 + `tick` / `feedback` / `stop`，按需实现 `command`）。
2. 在 `PluginManager::register` 注册；前端通过快照的 `plugins[]` 自动展示清单，通过 `nativeCommand` 透传插件命令。
3. 重新 `scripts\build.ps1` 即可打包。

## ⚠️ 已知限制

- NPU 专用功耗、频率与专用温度在 Windows 无公开读取接口，界面中对这些项显示 N/A 或系统热区近似值。
- **无法硬限制 NPU 到 5 W**：本机 Intel NPU 驱动只暴露只读功率域（`canControl=0`，`zesPowerSetLimits(5000)` 返回 unsupported），L0 频率域写入不改变实测功耗，Windows 电源模式叠加层与 OEM WMI 也没有精确瓦特档。NPUTune 的「精准功耗目标」是软目标：超目标自动降档并告警，但极端 NPU 满载时封装功耗仍可能高于目标。
- 「调整功耗」通过系统电源模式叠加层 + 进程 EcoQoS 实现，并非直接写 NPU 硬件功耗上限；叠加层生效需要基础方案为「平衡」，因此调档期间会临时切换并在退出时恢复。
- 模型优先跑在 NPU（OpenVINO EP）；仅当机器无 NPU、缺少 OpenVINO 插件或驱动异常时回退 CPU 单线程，并在模型页如实显示设备。
- 首次启动若遇到 ONNX Runtime 或模型加载失败，会自动回退规则启发式并在告警中说明原因。
- 仅支持 Windows x64。

## 📄 License

本项目采用 **[MITNC-1.0](LICENSE)**（MIT No Claude）协议，详见 `LICENSE`。
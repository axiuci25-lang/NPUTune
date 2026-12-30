<div align="center">

# ⚡ NPUTune

**Windows 上的 Intel NPU 功耗面板 · 小模型智能调档 · Rust 核心 + Miuix 界面**

[![License: MITNC](https://img.shields.io/badge/License-MITNC--1.0-blue.svg)](LICENSE)
![Platform](https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-0078D4?logo=windows)
![Rust](https://img.shields.io/badge/Rust-core-B7410E?logo=rust&logoColor=white)
![Kotlin](https://img.shields.io/badge/UI-Compose%20Multiplatform%20%2B%20Miuix-7F52FF?logo=kotlin&logoColor=white)
![Version](https://img.shields.io/badge/version-0.2.0-brightgreen)

实时监控 NPU 利用率 / CPU 封装功耗（RAPL Package）/ GPU 3D 与视频编解码引擎 / 温度，用 **ONNX 小型 GRU 策略模型 + 6 类专项负载识别 + Rust 在线微调** 在用户设定的区间内自动选择 1–5 档功耗策略，经 Windows 电源模式叠加层与进程 EcoQoS 落地。**单进程、无 Electron、无本地端口、数据全部保存在本机。**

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
<td align="center"><sub>CPU 封装功耗与核心/核显/内存拆分 · 手动档位 · 区间/温度墙/性能下限</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/screenshot-model.png" alt="算法小模型" /></td>
<td width="50%"><img src="docs/screenshot-settings.png" alt="设置与插件" /></td>
</tr>
<tr>
<td align="center"><sub>ONNX GRU + 在线微调 · 负载识别 · 概率/原因/贡献/决策历史 · 重置</sub></td>
<td align="center"><sub>托盘/主题/采样间隔（时间设置）· 数据后端 · 插件清单与告警</sub></td>
</tr>
</table>
</div>

> 截图为真机（Windows 11，150% DPI，真实后端）运行画面：界面采用 **CTFkit 最初版本（v1.8 经典 Miuix）**的设计语言 —— 纯黑背景、`#242424` 圆角卡片、白/浅灰文字与蓝色强调、彩色圆角徽标（PKG / P0 / P1 / DR）、居中标题顶栏与左侧 NavigationRail 导航。本机未运行 NPU 负载时 NPU 利用率显示 0%，NPU 专属功耗/频率无公开读数显示 N/A。

## ✨ 核心特性

- **📊 实时总览**：NPU 利用率、CPU 封装功耗（RAPL Package，与 LibreHardwareMonitor 的 CPU Package 同源）、GPU 3D / 视频编解码引擎利用率、系统热区温度、CPU 利用率、电池/接电状态，默认每 3 秒采样并刷新（采样间隔可调 0.5–300 秒，支持预设与自定义秒数）；统计条在窄窗口自动变为 2×2 网格。
- **⚡ 正确的功耗口径**：直接把 PDH `Energy Meter` 暴露的 RAPL 域拆成 **CPU 封装 Package / CPU 核心 PP0 / 核显·非核心 PP1 / 内存 DRAM** 四项展示，不再把 DRAM 误当封装功耗；无需内核驱动即可读取。
- **🎚 5 档功耗控制**：1 极省电 → 2 省电 → 3 均衡 → 4 性能 → 5 满血。
  - **智能模式**：ONNX GRU 小模型根据 6 类负载识别（空闲 / 轻办公 / NPU 推理 / 视频编解码 / 游戏图形 / 编译渲染）、温度、供电状态与用户偏好自动选档（均衡倾向），输出永远不越过你设定的区间。
  - **手动模式**：「功耗」页点击任意档位立即切到手动并生效，同时把这次选择作为个性化反馈样本交给在线模型。
- **🧠 小模型 + 在线学习**：随包内置 6.3 KB 的 GRU 骨干（14 维特征 → 16 维隐状态）+ Rust 实现的策略头；运行时只微调最后一层（SGD），**手动纠正是强标签立即学习**（1.5× 学习率 / 权重 1.5，写入经验回放并开启 20 个周期定向学习），**自动决策只作弱反馈**（权重 0.25，手动后升至 0.45）；权重持久化到本地，可一键重置回离线初值。模型明确固定为 **ONNX Runtime CPU EP 单线程**（约 6.3 KB、百微秒级推理，不占用 GPU/NPU）；界面显示的 GPU 占用只来自 Compose/Skia 绘制，且已移除常驻无限脉冲动画，空闲时不再持续重绘。模型不可用/预热期自动回退规则启发式并告警。
- **🔍 可解释性**：模型页展示 5 档概率、文字决策原因、Top-6 输入特征贡献（权重差 × 特征值）、当前负载类型与 4 路信号、最近 24 次决策历史、微调前后参数漂移 ‖ΔW‖ 与 Loss 起始→当前变化。
- **🛡 安全护栏**：温度墙硬保护（默认 80 °C，触顶强制 1 档并告警）、有负载时性能下限（默认 3 档）、智能区间夹紧、异常自动回退。
- **🖥 电源子设置保护**：为承载 Windows 电源模式叠加层临时切到“平衡”方案时，会把当前方案的白名单子设置（显示/视频 9 项、睡眠 10 项、处理器 95 项、硬盘 10 项、电池 4 项、PCIe 1 项、电源按钮/机盖 6 项）全部复制到平衡方案（本机实测 135 项），退出切回原方案后写回平衡方案全部原始值；复制与恢复均写入 JSONL 日志。启动、切换档位与退出都不会改变屏幕亮度、睡眠/关盘时间或处理器电源策略。
- **🖥 系统托盘常驻**：关闭窗口默认最小化到托盘，可在设置改为直接退出；支持开机自启（`HKCU\...\Run`，无需管理员）；退出时**自动恢复**原始电源方案与叠加层。
- **🎨 Miuix 界面**：Compose Multiplatform + `top.yukonga.miuix.kmp`（Miuix 的 Switch / Slider / RangeSlider 等组件），界面语言对齐 **CTFkit 最初版本（v1.8）**：纯黑背景 + 深灰圆角卡片 + 彩色圆角徽标、居中标题顶栏 + 左侧四页导航（总览 / 功耗 / 模型 / 设置）、深色 / 浅色主题（可跟随系统）。
- **🧩 通用插件框架**：统一清单（manifest）+ 生命周期（`tick` / `feedback` / `stop` / `command`）；首个插件 `npu.power`，在「设置 → 插件」卡片中展示能力与可控旋钮。
- **📝 本地 JSONL 日志**：可选记录每次采样与决策（5 MB 轮转），面板内可查看最近日志与告警。
- **📦 精简分发**：`jlink` 裁剪 JVM 运行时（75 MB），jpackage + WiX 生成 MSI 安装包（约 102 MB），支持自定义安装目录、每用户安装、开始菜单与桌面快捷方式。

## 📥 安装与运行

1. 到 [Releases](../../releases/latest) 下载 **`NPUTune-0.2.0.msi`**。
2. 双击安装（按用户安装，无需管理员权限；安装向导中可**自选安装目录**），自动创建开始菜单与桌面快捷方式。
3. 从开始菜单或桌面启动 **NPUTune**，窗口打开后即可看到实时数据；关闭窗口默认收进托盘，右键托盘图标可显示主面板或退出。

**系统要求**：Windows 10 / 11 x64。Intel Core Ultra（带 NPU）可获得完整体验；没有 NPU 的机器仍可读取 CPU / RAPL 功耗 / 温度（缺失项显示 N/A），也可在「设置 → 数据后端」切到 **模拟** 用合成负载演示智能调节。

> 卸载：Windows 设置 → 应用 → NPUTune → 卸载。卸载不会删除 `%APPDATA%\NPUTune\` 下的个人配置与日志，可手动清理。

## 🚀 快速上手

| 想做什么 | 在哪里操作 |
| --- | --- |
| 查看实时指标与当前策略 | 左侧栏「总览」：4 栏统计条、智能调节、当前生效策略、历史曲线 |
| 查看功耗拆分 | 左侧栏「功耗」：CPU 封装 Package / 核心 PP0 / 核显 PP1 / 内存 DRAM 四条进度条与大号读数 |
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
    A[NPU / CPU / GPU 3D / 视频引擎<br/>封装功耗 / 温度 / 供电 / 电池<br/>区间 / 6 类负载识别] -->|14 维特征| B[ONNX GRU 骨干<br/>hidden=16 · 6.3 KB]
    B -->|16 维隐特征| C[Rust 策略头<br/>16+14 → 5 线性 + softmax]
    D[14 维状态特征] --> C
    C --> E[1–5 档决策]
    E --> F[区间夹紧 · 温度墙 · 性能下限]
    F --> G[电源模式叠加层 + EcoQoS]
    H[手动档位 / 实际观测] -->|经验回放 · SGD| C
    I[模型异常/预热] --> J[规则启发式回退] --> F
```

- **离线预训练**（`python/make_model.py` + `train_offline.py`）：生成 GRU 骨干；用 6 类负载场景的合成状态样本 + 均衡倾向启发式训练最后一层（30 → 5），合成集准确率 84.9%，权重导出到 `assets/last_layer_init.json`。
- **在线微调**（`rust/.../model/mod.rs`）：只更新最后一层；手动纠正强标签立即 SGD（lr×1.5、权重 1.5）并进入 64 条经验回放，自动决策弱反馈权重 0.25（手动后 20 周期 0.45）；学习率默认 0.03。
- **负载识别**（`controller.rs`）：依据 NPU/CPU/GPU 3D/视频编解码利用率识别 6 类场景，规则目标：空闲→区间最低档、轻办公→2 档、视频编解码→3 档、游戏图形/编译渲染→至少 4 档、NPU 推理按负载与性能下限，再叠加非插电/低电量降档与温度墙保护。
- **来源透明**：快照 `source` 字段会标明当前决策来源：`model` / `heuristic` / `heuristic-no-model` / `warmup`。
- **隐私**：不联网、不上传；所有数据留在 `%APPDATA%\NPUTune\`。

## 🏗 架构

- **前端**：Kotlin + Compose Multiplatform 1.13 + Miuix 0.9.5（`miuix-ui-desktop` / `miuix-preference-desktop`），`SystemTray` 托盘，窗口自适应屏幕可用区域。
- **桥接**：JNI 同进程调用 `nputune_core.dll`（`nativeInit` / `nativeSnapshot` / `nativeCommand` / `nativeShutdown` / `nativeVersion`），没有 HTTP/WebSocket 服务。
- **核心**：Rust `nputune-core`（cdylib）—— 周期采样线程、配置持久化、通用插件框架、内置 `npu.power` 插件、Windows 真实后端 / 模拟后端、ONNX Runtime 推理。
- **打包**：Gradle fatJar（~70 MB）→ jlink 精简运行时（~75 MB）→ jpackage + WiX 3.14 → MSI（~102 MB）。

```
NPUTune/
├── app/                 Compose Multiplatform + Miuix 桌面前端
├── rust/crates/nputune-core/
│   ├── src/             engine / plugin / controller / model / backend(windows,mock) / jni_api
│   └── assets/          nputune_gru_h16.onnx · last_layer_init.json
├── python/              模型生成与离线预训练脚本
├── scripts/             build.ps1 · make_icon.ps1 · JniSmoke.java
├── docs/                架构设计 · Windows 接口调研 · 截图
├── LICENSE              MITNC-1.0
└── README.md
```

更多细节见 [`docs/architecture.md`](docs/architecture.md) 与 [`docs/windows-telemetry.md`](docs/windows-telemetry.md)。

## 🔍 能读什么、能控什么（诚实披露）

| 能力 | 状态 | 来源 |
| --- | --- | --- |
| NPU 利用率 | ✅ 可读 | PDH `GPU Engine` 的 `engtype_neural` 实例（空闲时无实例 → 0%） |
| CPU 封装 / 核心 / 核显 / 内存功耗 | ✅ 可读 | PDH `Energy Meter`（RAPL，mW）：`rapl_package0_pkg` / `_pp0` / `_pp1` / `_dram`，按域后缀分类而非前缀 |
| 温度 | ✅ 可读（系统热区） | PDH `Thermal Zone Information`，并非 NPU 专用温度 |
| CPU 利用率 / 电池 / 接电 | ✅ 可读 | `GetSystemTimes` / `GetSystemPowerStatus` |
| GPU 3D / 视频编解码引擎利用率 | ✅ 可读 | 同 `GPU Engine` 的 `engtype_3D` 与 `engtype_VideoDecode/VideoEncode/VideoProcessing` 实例 |
| NPU 专用功耗、频率 | ❌ 无公开接口 → 显示 N/A | 仅 Intel PMT 遥测，Windows 无公开协议 |
| DRAM 功耗 | ✅ 可读（本机约 0.1–0.3 W） | 同 `Energy Meter` 的 `rapl_package0_dram` |
| 调 NPU 功耗上限（直接写） | ❌ 无公开接口 | IGCL 仅 GPU，IPF/DTT 无 NPU 参与者 |
| 可控旋钮 | ✅ | ① 电源模式叠加层（节能/平衡/性能）② NPU 活跃进程 EcoQoS |

## 🔧 从源码构建

**准备**（Windows x64）：

1. **Rust GNU 工具链**（`stable-x86_64-pc-windows-gnu`）+ **MinGW-w64**（提供 `dlltool.exe` 等）
2. **JDK 21**（含 `jpackage` / `jlink`）
3. **Gradle 9.9.4**（首次构建需联网拉取 Compose/Miuix 依赖）
4. **ONNX Runtime 1.x win-x64** 动态库 `onnxruntime.dll`（NuGet 包 `Microsoft.ML.OnnxRuntime` 的 `runtimes/win-x64/native/onnxruntime.dll`）
5. **WiX 3.14**（`candle.exe` / `light.exe`，仅生成 MSI 时需要）

**一键构建**：

```powershell
pwsh -File scripts\build.ps1
```

可用环境变量覆盖工具路径：`JDK21_HOME`、`RUST_BIN`、`MINGW_BIN`、`ORT_DLL`、`GRADLE_BAT`、`WIX_HOME`、`NPUTUNE_TOOLS`。脚本会依次执行：`cargo test --release` → `cargo build --release` → `gradle fatJar` → 汇总输入 → `jpackage app-image` → `jpackage msi`。

**产物**：

- `dist\app-image\NPUTune\NPUTune.exe`（免安装目录版）
- `dist\NPUTune-0.2.0.msi`（安装包）

**开发期直接跑**：把 `app\build\libs\nputune-app.jar`、`nputune_core.dll`、`onnxruntime.dll` 放同一目录，设置 `NPUTUNE_ORT_DLL` 后 `java -jar nputune-app.jar`（或直接运行同目录的 `NPUTune.exe`）。

## ✅ 测试与验证

| 项目 | 结果 |
| --- | --- |
| `cargo test --release`（控制器/模型/引擎/RAPL/配置迁移共 16 个测试，15 个默认运行 + 1 个真机冒烟） | **15 passed, 0 failed**（1 ignored 真机冒烟） |
| `cargo test --release real_backend_smoke -- --ignored --nocapture`（真机 Core Ultra 7 256V） | **通过**：复制原方案 135 项子设置到平衡（127 项逐项一致，8 项隐藏处理器性能项由 Windows 叠加层动态接管），叠加层切换 1→5、亮度保持 30%/3600s；退出恢复原方案并写回 135/135 项，平衡方案写回 135/135 项、0 项差异 |
| `scripts/JniSmoke.java`（真实 DLL） | **通过**：版本、真实后端、模型加载、手动档位、非法参数拒绝、智能模式、退出恢复 |
| jpackage app-image 启动 | **通过**：窗口标题、实时数据、`source=model`、日志落盘 |
| 新版界面（总览 / 功耗 / 模型 / 设置）真机截图与模拟后端验证 | **通过**：四页渲染、深/浅主题、手动/智能切换与模型概率图 |
| 启动不改屏幕亮度（真机冒烟） | **通过**：原方案卓越性能亮度 30% / 关屏 3600s，切到平衡承载叠加层时活动方案保持 30% / 3600s（不跟随平衡方案默认 75%）；退出后恢复原方案，平衡方案原亮度 75% 与关屏 300s 写回 |
| MSI 安装 → 启动 → 退出 → 卸载（自定义目录） | **通过**：静默安装到自定义目录；启动后真实后端日志写入 `package_power_w / cores_power_w / graphics_power_w / dram_power_w` 且 `source=model`，运行中切到平衡方案承载叠加层，正常关闭后恢复原「卓越性能」方案；卸载后目录与卸载项清理干净 |

重新运行真机冒烟：设置 `NPUTUNE_ORT_DLL` 指向 `onnxruntime.dll` 后执行 `cargo test --release -- --ignored real_backend_smoke --nocapture`。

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
- 「调整功耗」通过系统电源模式叠加层 + 进程 EcoQoS 实现，并非直接写 NPU 硬件功耗上限；叠加层生效需要基础方案为「平衡」，因此调档期间会临时切换并在退出时恢复。
- 首次启动若遇到 ONNX Runtime 或模型加载失败，会自动回退规则启发式并在告警中说明原因。
- 仅支持 Windows x64。

## 📄 License

本项目采用 **[MITNC-1.0](LICENSE)**（MIT No Claude）协议，详见 `LICENSE`。
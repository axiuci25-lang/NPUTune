# 架构与设计

NPUTune 是一个 Windows 托盘常驻的 **Intel NPU 功耗调节面板**：Rust 负责采样、策略与调控，Compose Multiplatform + Miuix 负责界面，两者通过 JNI 在**同一进程**内交互（没有本地 HTTP 端口，也没有 Electron/WebView）。

```
┌──────────────────────────── NPUTune.exe (jpackage 启动器) ────────────────────────────┐
│  JVM：Compose Desktop + Miuix（app/src/main/kotlin/com/nputune）                        │
│   Main.kt     托盘图标/菜单、窗口、主题(跟随系统)、复用 CoreClient                         │
│   ui/App.kt   左侧栏四页：总览 / 功耗 / 模型 / 设置（插件与告警），CTFkit 经典 Miuix 设计系统 │
│        │  JNI 同进程调用（NativeBridge）                                                │
│        ▼                                                                                │
│  nputune_core.dll（Rust，rust/crates/nputune-core）                                      │
│   jni_api.rs      nativeInit / nativeSnapshot / nativeCommand / nativeShutdown / nativeVersion
│   engine.rs       周期采样线程、配置持久化、命令路由、告警冷却、退出恢复                     │
│   plugin.rs       通用插件协议 Plugin trait + PluginManager；内置首个插件 npu.power        │
│   controller.rs   14 维特征、6 类负载识别、均衡倾向规则启发式（模型回退）                    │
│   model/mod.rs    ONNX Runtime 加载 GRU 骨干 → 隐状态 h + 14 维特征 → Rust 线性头 → 5 档   │
│                   可解释性（概率/原因/贡献/历史）+ 手动强/自动弱 SGD，保存 model_last_layer.json │
│   backend/        windows.rs：真实指标/控制/135 项电源子设置保护；mock.rs：可复现场景（idle/office/light/heavy/burst/thermal/video/game/compile）
│   config.rs       默认值 + 范围校验；logging.rs：JSONL 采样日志（5MB 轮转 .1）             │
│        │  Win32 API（PDH / PowrProf / kernel32 / advapi32）                              │
│        ▼                                                                                │
│  Windows：PDH 计数器 · 电源方案叠加层 · 进程 EcoQoS · GetSystemTimes · 电池状态             │
│  ONNX Runtime 1.24.1 + OpenVINO EP（NPU 插件 + TBB 等 11 个精简 DLL，约 40 MB，随包分发）  │
└────────────────────────────────────────────────────────────────────────────────────────┘
```

## 目录结构

| 路径 | 说明 |
| --- | --- |
| `rust/crates/nputune-core/` | Rust 核心动态库（cdylib），内嵌 ONNX 模型与初始权重 |
| `rust/crates/nputune-core/assets/` | `nputune_gru_h16.onnx`（6475 B，GRU 骨干）、`last_layer_init.json`（离线预训练策略头，30→5） |
| `app/` | Kotlin + Compose Multiplatform + Miuix 桌面前端（Gradle 9.9.4 / Kotlin 2.5.0 / Compose 1.13.0 / jvmToolchain 21） |
| `python/` | 模型生成与离线预训练脚本（`make_model.py`、`train_offline.py`）与压测负载 `load_gen.py` |
| `scripts/` | `build.ps1` 一键构建、`make_icon.ps1` 生成 ICO、`JniSmoke.java` JNI 冒烟、`run-regression.ps1` 一键回归、`test-npu.ps1` NPU 真机回归、`test-msi.ps1` MSI 自动化验证、`stress-power-target.ps1` 功耗目标压测 |
| `docs/` | 本文档、测试与压测指南（`testing.md`）、Windows 接口调研（`windows-telemetry.md`）、真实截图 |

## 插件框架

`plugin.rs` 定义了与具体功能无关的插件协议，`npu.power` 是第一个插件，未来功能（如 GPU 功耗、风扇曲线）只需实现 `Plugin` 并注册到 `PluginManager`：

```rust
pub trait Plugin: Send {
    fn manifest(&self) -> PluginManifest;                                  // 清单
    fn tick(&mut self, sample: &Sample, cfg: &Config, smart: bool) -> PluginDecision; // 周期决策
    fn feedback(&mut self, sample: &Sample, cfg: &Config, manual_level: u8);          // 手动档位反馈
    fn reset_model(&mut self);                                             // 重置在线模型
    fn stop(&mut self);                                                    // 退出前持久化
    fn command(&mut self, cmd: &str, payload: &Value) -> Option<Result<Value, String>>; // 插件自定义命令
}
```

`npu.power` 清单（快照中的 `plugins[]`）：

- **id** `npu.power`，**name** `NPU 功耗面板`，**version** `0.3.1`
- **capabilities**：`telemetry:npu_util` `telemetry:package_power` `telemetry:temperature` `telemetry:gpu_video_engine` `control:power_overlay` `control:power_subsets` `control:process_ecoqos` `control:software_power_target` `policy:heuristic` `policy:onnx_gru_online` `policy:explainable` `policy:load_classifier`
- **knobs**：Windows 电源模式叠加层（节能/平衡/性能）；处理器电源子设置（最小/最大处理器状态）；NPU 活跃进程效率模式（EcoQoS）；软件功耗目标（0.5–45.0 W，0.1 W 步进）

## 智能策略模型

- **输入（14 维，按采样间隔归一化；默认 3 秒）**：NPU 利用率、CPU 封装功耗、温度、距温度墙裕度、CPU 利用率、是否接电、电池电量、区间下限、区间上限、负载类别（0–5 / 5）、GPU 3D 利用率、视频编解码利用率、NPU 活跃标志、GPU 活跃标志。
- **负载识别（6 类）**：空闲 / 轻办公 / NPU 推理 / 视频编解码 / 游戏图形 / 编译渲染；阈值 NPU≥8%→NPU 推理，视频≥12%→视频编解码，GPU 3D≥18%→游戏图形，CPU≥60%→编译渲染，否则低负载→轻办公/空闲。
- **骨干**：单层 GRU，输入 14 → 隐层 16（`nputune_gru_h16.onnx`，6475 B，由 `python/make_model.py` 生成；ONNX 输入 `features[1,1,14]` + `h_in[1,1,16]`，输出 `y_h`）；通过 ONNX Runtime 2.0 rc.15（`api-24` + `openvino` feature）优先创建 **OpenVINO Execution Provider · device_type=NPU** 会话，把 GRU 图编译到 Intel NPU（AI Boost）执行；模型状态 `device` 如实写入「NPU · OpenVINO NPU 插件（AI Boost）」。仅当缺少插件/驱动或编译失败时回退 CPU EP 单线程并标注「NPU 不可用回退」。
- **策略头**：Rust 内实现的 30 → 5 线性 + softmax（16 维隐特征 + 14 维当前特征），初始权重来自 `last_layer_init.json`（6 类场景合成数据离线训练，700 epochs，训练集准确率 84.9%）。
- **可解释性**：每次推理输出 5 档概率、中文原因（含负载识别提示）、Top-6 特征贡献（最高概率档与其他档的权重差 × 特征值）与最近 24 条决策历史。
- **在线微调**：手动纠正为强标签——立即以 1.5× 学习率、1.5 倍样本权重执行 SGD，写入 64 条经验回放池并开启 20 个周期的定向学习（期间自动反馈权重 0.25→0.45，并回放手动样本 0.6）；自动决策仅作弱反馈（权重 0.25）；只更新最后一层，权重持久化，可重置回离线初值。
- **安全边界**：
  - 智能模式输出永远被夹在用户设定的 `[min_level, max_level]` 区间；
  - 温度 ≥ 温度墙（默认 80 °C）时强制降到 1 档并告警（硬保护）；
  - 游戏图形与编译渲染至少 4 档（且不低于性能下限），视频编解码 3 档，轻办公 2 档，NPU 推理按负载分数与性能下限；非插电 -0.8、低电量 -0.5，再夹紧区间；
  - 模型缺失/加载失败/预热期内自动退回规则启发式（`source` 字段标明 `heuristic` / `heuristic-no-model` / `model` / `warmup`），并产生告警；
  - 连续异常或后端不可用时保持安全档并在面板告警。

## 功耗档位如何落地

| 档位 | 叠加层（`PowerSetActiveOverlayScheme`） | 语义 |
| --- | --- | --- |
| 1 | `best-power-efficiency`（961cc777-2547-4f9d-8174-7d86181b8a7a） | 极省电 |
| 2 | `best-power-efficiency` | 省电 |
| 3 | `balanced`（全零 GUID） | 均衡 |
| 4 | `best-performance`（ded574b5-45a0-4f42-8737-46345c09c238） | 性能 |
| 5 | `best-performance` | 满血 |

同时在每个 tick 对「持有 NPU 句柄且当期有 GPU Engine 实例」的进程施加 EcoQoS（`SetProcessInformation(ProcessPowerThrottling)`，`ControlMask = StateMask = 1`），退出时恢复。

> **实测坑与处理**：`PowerSetActiveOverlayScheme` 只在基础电源方案为「平衡」时真正生效；若用户原方案是「卓越性能」等，API 返回成功但 effective overlay 仍为零。NPUTune 会在需要承载叠加层时临时把基础方案切到平衡，并在退出/切回时恢复原方案（若原方案是内置卓越性能模板被切走后被系统删除，会用 `PowerDuplicateScheme` + 内置模板 GUID 重建并激活）。切换前会通过 `PowerEnumerate` 读取当前方案白名单子设置（显示/视频 9、睡眠 10、处理器 95、硬盘 10、电池 4、PCIe 1、电源按钮/机盖 6，共 135 项）复制到平衡方案并保存平衡原值；退出恢复原方案后写回平衡原值；复制与恢复通过后端事件写入 JSONL（`event=backend`）。面板会明确提示这一临时切换。

## 精准功耗目标（软件策略）

- 配置 `power_target_w`（默认 `0.0` 关闭；有限正数按 0.1 W 取整并夹在 `0.5–45.0`），命令 `set_power_target`（`{ "power_target_w": 5.0 }`，传 0 关闭）。
- `tick()` 用实测 RAPL 封装功耗 `package_power_w` 与目标比较：`p > target + 0.15` 视为超限，按超出量降档（超出 >1.5 W 直接压到 1 档，否则降 1 档），`source` 追加 `+power_target`，写入告警并记录日志字段 `power_target_w` / `power_target_exceeded`；快照返回 `power_target` 对象（`w/enabled/exceeded/over_w/hardware_writable:false/note`）。
- **硬件限制实测**：Intel NPU Level Zero Sysman 功率域 `defaultLimit=17000 mW、minLimit=maxLimit=-1、canControl=0`，`zesPowerSetLimits(5000)` 返回 `0x78000003`（unsupported feature）；频率域可写（100–1950 / 100–1200 MHz）但不改变吞吐与封装功耗；L0 能量计数器读数不可信（重载仍 <0.2 W）；Windows 电源模式叠加层与 OEM WMI 均无精确瓦特写入口。因此该目标明确是**软件策略**，不宣称硬件 5 W 限幅。
- 顺带修复：`set_settings` 的采样周期校验从 250..10000 ms 放宽到 250..300000 ms，与界面 0.5–300 秒设置一致。

## 数据与隐私

- 数据目录：`%APPDATA%\NPUTune\`
  - `config.json`：用户设置（带范围校验与缺省合并）；
  - `logs\nputune.jsonl`：采样/决策日志（可在设置关闭），单文件 5 MB 轮转 `.1`；
  - `model_last_layer.json`：在线微调后的策略头权重（v2 持久化，旧 LSTM 20 维权重自动忽略）；
  - `nputune_gru_h16.onnx`：首次启动时由内嵌资源释放。
- 不联网、不上报、不扫描文件；仅读取系统性能计数器与电源状态，仅修改叠加层与进程 QoS。

## 配置项（`config.json` 默认值）

| 键 | 默认 | 说明 |
| --- | --- | --- |
| `mode` | `smart` | `smart` 智能 / `manual` 手动 |
| `manual_level` | `3` | 手动档位 1..5 |
| `min_level` / `max_level` | `1` / `5` | 智能模式可调区间 |
| `temp_wall_c` | `80.0` | 温度墙（55..100 °C） |
| `perf_floor` | `3` | 有负载时性能下限 |
| `autostart` | `false` | 开机自启（写 `HKCU\...\Run`） |
| `minimize_to_tray` | `true` | 关闭窗口时最小化到托盘（关闭则直接退出并恢复电源方案） |
| `theme` | `system` | `system` / `light` / `dark` |
| `config_version` | `1` | 配置版本；缺失时把旧默认 1000 ms 一次性迁移为 3000 ms |
| `sample_interval_ms` | `3000` | 采样间隔（250..300000 ms，即 0.5–300 秒；设置页支持预设与自定义秒数） |
| `backend` | `real` | `real` 真实指标 / `mock` 合成负载（无 NPU 机器可演示） |
| `mock_scenario` | `light` | `idle` / `office` / `light` / `heavy` / `burst` / `thermal` / `video` / `game` / `compile` |
| `log_samples` | `true` | 是否写 JSONL 采样日志 |
| `model_learning_rate` | `0.03` | 在线微调学习率（0..0.5） |
| `power_target_w` | `0.0` | 精准功耗目标（W）；0 关闭，否则 0.5..45.0、0.1 W 步进（软件策略） |

## 命令接口（JNI `nativeCommand` / 快照）

- 引擎命令：`get_state`、`set_mode`、`set_manual_level`、`set_bounds`、`set_temp_wall`、`set_perf_floor`、`set_power_target`、`set_settings`、`set_backend`、`set_mock_scenario`、`set_learning_rate`、`reset_model`、`clear_alerts`、`get_logs`、`tick_now`。
- 插件命令由 `PluginManager::dispatch_command` 路由；当前 `npu.power` 通过引擎命令复用。
- 每次命令返回 `{ok, data|error, state}` 结构；JNI 冒烟脚本见 `scripts/JniSmoke.java`。

## 测试

- `cargo test --release`（当前 23 passed, 0 failed, 2 ignored）：控制器规则/特征/负载分类/区间约束；模型（NPU 设备加载、GRU 前向、在线微调、手动强反馈、重置/持久化、输入维度校验）；引擎（mock 端到端、温度墙保护、无模型告警回退、软件功耗目标降档与容差/配置夹紧、采样周期 250–300000 ms 边界、后端事件日志、快照 `source` 与日志一致、告警冷却键对变化读数稳定）；RAPL 域分类回归；插件清单能力/旋钮；GPU Engine 实例名解析与 NPU 引擎判定（`engtype_neural` 或非 GPU 适配器上的 `engtype_compute`，`engine_key` 不含 PID）。
- `scripts\test-npu.ps1`：运行被默认忽略的 `gru_really_runs_on_intel_npu`，要求 GRU 在 Intel NPU（OpenVINO EP）上完成前向并输出归一化概率。
- `scripts\JniSmoke.java`（或 `run-regression.ps1` 第 3 步）：真实 DLL 的 JNI 初始化、快照、手动档位、非法参数拒绝、智能模式切换、`set_power_target`（5.0 W 接受、0.1 W 拒绝、0 关闭、`hardware_writable=false`）、退出恢复。
- `scripts\test-msi.ps1`：MSI 静默安装到隔离目录 → 版本/12 DLL/许可校验 → 隔离配置启动并断言 NPU 模型与 0.5 W 软件功耗目标生效（超限降档、`source=model+power_target`）→ 正常退出恢复电源方案 → 安装目录 JNI 探针 → 卸载清理干净。
- `scripts\stress-power-target.ps1` + `python\load_gen.py`：CPU/NPU/混合负载压测，解析 JSONL 输出 `build\stress\run-*\summary.{json,txt}`（封装功耗分布、超目标占比、档位/负载分类、NPU 利用率）。
- 完整用法、参数、基线结果与故障排查见 [`docs/testing.md`](testing.md)。
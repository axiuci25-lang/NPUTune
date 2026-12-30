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
│   controller.rs   10 维特征、规则启发式（模型不可用/预热期的回退）                           │
│   model/mod.rs    ONNX Runtime 加载 LSTM 骨干 → 隐特征 h + 状态特征 → Rust 线性头 → 5 档   │
│                   在线微调最后一层（SGD + 经验回放），权重保存 model_last_layer.json       │
│   backend/        windows.rs：真实 Windows 指标与控制；mock.rs：可复现场景（idle/light/heavy/burst/thermal）
│   config.rs       默认值 + 范围校验；logging.rs：JSONL 采样日志（5MB 轮转 .1）             │
│        │  Win32 API（PDH / PowrProf / kernel32 / advapi32）                              │
│        ▼                                                                                │
│  Windows：PDH 计数器 · 电源方案叠加层 · 进程 EcoQoS · GetSystemTimes · 电池状态             │
│  onnxruntime.dll（Microsoft ONNX Runtime 1.x win-x64，随包分发）                          │
└────────────────────────────────────────────────────────────────────────────────────────┘
```

## 目录结构

| 路径 | 说明 |
| --- | --- |
| `rust/crates/nputune-core/` | Rust 核心动态库（cdylib），内嵌 ONNX 模型与初始权重 |
| `rust/crates/nputune-core/assets/` | `nputune_lstm_h16.onnx`（7.5 KB，LSTM 骨干）、`last_layer_init.json`（离线预训练策略头） |
| `app/` | Kotlin + Compose Multiplatform + Miuix 桌面前端（Gradle 9.9.4 / Kotlin 2.5.0 / Compose 1.13.0 / jvmToolchain 21） |
| `python/` | 模型生成与离线预训练脚本（`make_model.py`、`train_offline.py`） |
| `scripts/` | `build.ps1` 一键构建、`make_icon.ps1` 生成 ICO、`JniSmoke.java` JNI 冒烟测试 |
| `docs/` | 本文档、Windows 接口调研、真实截图 |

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

- **id** `npu.power`，**name** `NPU 功耗面板`，**version** `0.1.1`
- **capabilities**：`telemetry:npu_util` `telemetry:package_power` `telemetry:temperature` `control:power_overlay` `control:process_ecoqos` `policy:heuristic` `policy:onnx_lstm_online`
- **knobs**：Windows 电源模式叠加层（节能/平衡/性能）；NPU 活跃进程效率模式（EcoQoS）

## 智能策略模型

- **输入（10 维，按 1 秒采样归一化）**：NPU 利用率、CPU 封装功耗（RAPL Package）、温度、距温度墙裕度、CPU 利用率、是否接电、电池电量、智能区间下限、智能区间上限、负载类型（按 NPU 利用率分 4 档）。
- **骨干**：单层 LSTM，输入 10 → 隐层 16（`nputune_lstm_h16.onnx`，约 7.5 KB，由 `python/make_model.py` 生成，可附 `y_h` 状态输出支持跨 tick 记忆）。
- **策略头**：Rust 内实现的 20 → 5 线性 + softmax（16 维隐特征 + 4 维状态特征：上一步档位 one-hot 的压缩/当前负载/模式等，详见 `model/mod.rs` 与 `train_offline.py` 对齐实现），初始权重来自 `last_layer_init.json`（离线合成数据拟合启发式规则）。
- **在线微调**：每次调控后按「实际观测到的功耗/温度/负载」构造目标分布，用带经验回放的 SGD 只更新最后一层；学习率可配（默认 0.03）。用户切到手动档位时，该档位同时作为个性化反馈样本进入回放池。
- **安全边界**：
  - 智能模式输出永远被夹在用户设定的 `[min_level, max_level]` 区间；
  - 温度 ≥ 温度墙（默认 80 °C）时强制降到 1 档并告警（硬保护）；
  - 有负载（NPU 利用率 ≥ 30%）时不低于性能下限档位（默认 3 档）；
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

> **实测坑与处理**：`PowerSetActiveOverlayScheme` 只在基础电源方案为「平衡」时真正生效；若用户原方案是「卓越性能」等，API 返回成功但 effective overlay 仍为零。NPUTune 会在需要承载叠加层时临时把基础方案切到平衡，并在退出/切回时恢复原方案（若原方案是内置卓越性能模板被切走后被系统删除，会用 `PowerDuplicateScheme` + 内置模板 GUID 重建并激活）。面板会明确提示这一临时切换。

## 数据与隐私

- 数据目录：`%APPDATA%\NPUTune\`
  - `config.json`：用户设置（带范围校验与缺省合并）；
  - `logs\nputune.jsonl`：采样/决策日志（可在设置关闭），单文件 5 MB 轮转 `.1`；
  - `model_last_layer.json`：在线微调后的策略头权重；
  - `nputune_lstm_h16.onnx`：首次启动时由内嵌资源释放。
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
| `sample_interval_ms` | `1000` | 采样周期（250..10000 ms） |
| `backend` | `real` | `real` 真实指标 / `mock` 合成负载（无 NPU 机器可演示） |
| `mock_scenario` | `light` | `idle` / `light` / `heavy` / `burst` / `thermal` |
| `log_samples` | `true` | 是否写 JSONL 采样日志 |
| `model_learning_rate` | `0.03` | 在线微调学习率（0..0.5） |

## 命令接口（JNI `nativeCommand` / 快照）

- 引擎命令：`get_state`、`set_mode`、`set_manual_level`、`set_bounds`、`set_temp_wall`、`set_perf_floor`、`set_settings`、`set_backend`、`set_mock_scenario`、`set_learning_rate`、`reset_model`、`clear_alerts`、`get_logs`、`tick_now`。
- 插件命令由 `PluginManager::dispatch_command` 路由；当前 `npu.power` 通过引擎命令复用。
- 每次命令返回 `{ok, data|error, state}` 结构；JNI 冒烟脚本见 `scripts/JniSmoke.java`。

## 测试

- `cargo test`（12 个单元测试）：控制器规则/特征/区间约束 5 个；模型 3 个（ONNX LSTM 前向、在线更新、输入维度校验）；引擎 3 个（mock 端到端、温度墙保护、无模型告警回退）；RAPL 域分类 1 个（防回归：`rapl_package0_dram` 不得被当成封装功耗）。
- `cargo test -- --ignored real_backend_smoke`：真机（Core Ultra 7 256V / Intel AI Boost NPU）读取与叠加层切换/恢复验证。
- `scripts/JniSmoke.java`：真实 DLL 的 JNI 初始化、快照、手动档位、非法参数拒绝、智能模式切换、退出恢复。
- 安装包：MSI 静默安装到自定义目录 → 启动 → 确认模型推理与电源方案切换 → 正常退出恢复原方案 → 卸载清理干净。
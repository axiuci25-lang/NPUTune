# Windows 侧接口调研与实测结论

测试机：Intel Core Ultra 7 256V（Lunar Lake），Intel AI Boost NPU（PCI `8086:643E`），驱动 `32.0.100.4724`，Windows 11 x64，1920×1200 @150%。

## 1. 可读取的指标（真实后端 `backend=real`）

| 指标 | 数据源 | 实测结果 / 说明 |
| --- | --- | --- |
| NPU 利用率 | PDH `\GPU Engine(*)\Utilization Percentage` 过滤 `engtype_neural`，或独立 NPU 适配器上的 `engtype_compute` | 可读；本机 Core Ultra 7 256V 的 AI Boost 以独立适配器（无 3D 引擎）的 `engtype_compute` 暴露，NPU 压测期间实测约 40%（对照 `engtype_neural` 始终无实例）。实现上先收集带 `engtype_3d` 的 GPU 适配器，再把非 GPU 适配器上的 `compute` 与所有 `neural` 视为 NPU；同引擎跨进程按 `engine_key`（去 PID）累加，避免多进程拆散。NPU 空闲时无活动实例，显示 0% 并在 notes 说明 |
| CPU 封装 / 核心 / 核显 / 内存功耗 | PDH `\Energy Meter(*)\Power`（RAPL，单位 mW） | 可读：实例名 `rapl_package0_pkg`（Package，空闲数瓦到十余瓦、活跃可达约 27 W）、`rapl_package0_pp0`（CPU 核心，约 0.8–22 W）、`rapl_package0_pp1`（核显/非核心，约 0.1–0.4 W）、`rapl_package0_dram`（内存，约 0.1–0.3 W） |
| DRAM 功耗 | 同上计数器 `rapl_package0_dram` | 可读（约 0.1–0.3 W），单独列出，不再被误当封装功耗 |
| 温度 | PDH `\Thermal Zone Information(*)\High Precision Temperature`（0.1 K，取最大热区） | 可读：约 27.9 °C；是系统热区读数，**不是 NPU 专用温度** |
| CPU 利用率 | `GetSystemTimes` 两次差分 | 可读 |
| 电池 / 是否接电 | `GetSystemPowerStatus` | 可读 |

### 1.1 功耗读数坑与修复（与 BibaYanji 对照）

- **BibaYanji 的做法**：它的 `SensorMonitorService` 用 LibreHardwareMonitor 的 CPU `Power "Package"` 传感器，底层是 Intel RAPL MSR（`MSR_PKG_ENERGY_STATUS` 等），在 Windows 上需要 PawnIO 内核驱动；对 CPU 封装功耗而言这是单一权威口径。
- **本机的同源数据**：Windows 自带的 PDH `Energy Meter` 已直接暴露同一组 RAPL 域，无需内核驱动。
- **旧版 bug 根因**：所有实例名都带 `package` 前缀（`rapl_package0_pkg`、`rapl_package0_pp0`、`rapl_package0_pp1`、`rapl_package0_dram`）。旧代码用 `name.contains("package") && soc_w.is_none()` 先匹配，结果第一个命中的是 `rapl_package0_dram`（约 0.1–0.2 W）被当成 SoC 封装功耗，`pkg` 反而被跳过，`dram` 恒为 null。
- **修复**：`classify_rapl_domain()` 先按后缀/关键字判定 `pp0`（核心）、`pp1`（核显/非核心）、`dram`（内存），排除 `platform/psys` 与 `_total`，最后才把 `pkg/package` 归为 CPU Package；四个域分别累加后 `/1000` 转为 W。快照输出 `power.package_w / cores_w / graphics_w / dram_w`，并保留 `soc_w`（=package）与 `cpu_w`（=cores）兼容别名；`rapl_tests` 防回归。
- **实测（Core Ultra 7 256V）**：空闲 Package 约 2.7–15.6 W（此前错误显示 0.1 W，实际那是 DRAM 域），核心约 0.8–12.3 W，核显 0.10–0.12 W，内存 0.12–0.15 W；Agent 活跃时 Package 可达约 27 W。

## 2. 不可读取的指标（无公开接口）

| 指标 | 调研结论 |
| --- | --- |
| NPU 专属功耗 `VPU_ENERGY` | 仅 Intel PMT 遥测暴露，Windows 没有公开协议/计数器；真实后端 `npu_power_w` 恒为 `None`，面板 N/A |
| NPU 频率 `VPU_WORKPOINT` | 同上，`npu_freq_mhz` 恒为 `None`，面板 N/A |
| NPU 专用温度 | 仅 Intel PMT 遥测；当前用系统热区最大值近似并在界面明确标注 |
| 直接写 NPU 功耗上限 | **实测结论：无公开可写路径**。Level Zero Sysman 只有一个功率域：`defaultLimit=17000 mW`、`minLimit=maxLimit=-1`、`canControl=0`，`zesPowerGetLimitsExt` 返回 0 个 limit 描述符；`zesPowerSetLimits(5000)` 返回 `2013265923`（`0x78000003`，unsupported feature），恢复 17000 同样不支持。L0 频率域 0/1 可写（100–1950 / 100–1200 MHz）但设置后吞吐与实测封装功耗不变。Windows 电源模式叠加层（含 best-power-efficiency）与 OEM WMI `EmdAcpi_PowerPlanMode.SetPowerPlanMode` 在 NPU 重载下封装仍约 17–18 W。故 NPUTune 提供「软件功耗目标」（见 3.3），不宣称硬限幅 |
| NPU 专属功耗候选（Level Zero 能量计数器） | L0 能量计数器实测待机约 0.044 W、重载约 0.05–0.16 W，与封装 RAPL 增量（非 CPU 部分约 10–11 W）严重不符，判定不可信/统计口径不对，不予展示 |

## 3. 可控旋钮

### 3.1 当前电源方案的处理器限制档（唯一电源控制旋钮）

- **只写处理器子组 5 项**：`PROCTHROTTLEMIN`（固定 5%）、`PROCTHROTTLEMAX`、`CPMINCORES/CPMAXCORES`（最少/最多核心数）、`PERFBOOSTMODE`（睿频模式），且只写当前活动电源方案原有 AC/DC 通道。
- **绝不触碰其它任何设置**：不调用 `PowerSetActiveOverlayScheme` 写叠加层，不切换到「平衡」或其它方案，不读写亮度、息屏、睡眠、硬盘、电池、PCIe、电源按钮等子设置。历史版本的“临时切平衡 + 跨方案复制 135 项子设置”方案已彻底移除（叠加层在非平衡方案下不生效、且切换方案会导致用户睡眠/息屏时间被改）。
- **立即生效的关键**：只调 `PowerWrite*ValueIndex` 不会改变运行中的硬件策略；写入后必须对**同一个**活动方案调用 `PowerSetActiveScheme(null, &cur)` 重新激活，再逐项回读校验。实测写入 20/25/0 后若不激活，4 线程满载仍约 27–31 W；同方案激活后降到 **5.47–5.52 W**。
- **回读校验与重试**：激活同方案时 Windows 可能重算隐藏的直流项（早期 QA 发现直流 `CPMINCORES` 被重算为 100% 且退出不恢复）；现在每次写入/恢复都会回读 5 项 AC/DC 比对，不一致则重写一次再校验，失败则回滚原值并报错，不会把失败当成功。
- **原值备份落盘与异常退出恢复**：写入前把所属方案 GUID 与 5 项处理器原值写到 `%APPDATA%\NPUTune\cpu_cap_backup.json`（只接受这 5 个处理器 GUID，篡改/损坏文件中的其它项一律忽略）；解除限制、关闭目标、正常退出时写回原值 + 同方案激活 + 回读校验并删除备份。进程被强杀/崩溃时备份保留，下次启动 `recover_stale_cpu_cap()` 自动写回原值、激活同方案并校验，同时在事件日志记录“检测到上次异常退出残留的处理器限制档：已恢复…”。
- **档位映射（1–5 档直接映射处理器限制档）**：1 档 = 最大 15% / 核心 15% / 关睿频（约 3.8 W）；2 档 = 20% / 25% / 关睿频（约 5.5 W）；3 档 = 100% / 100% / 关睿频（约 10.4 W）；4 档 = 60% / 100% / 睿频受限（约 24.1 W）；5 档 = 不施加限制，恢复原值。
- **实测验证（2026-12-31，新 app-image，5 W 目标，4 线程自旋负载）**：活动方案始终是用户原「卓越性能」`82948b79-…`；写入 `PROCTHROTTLEMIN 5/5`、`PROCTHROTTLEMAX 20/20`、`CPMINCORES 25/25`、`CPMAXCORES 25/25`、`PERFBOOSTMODE 0/0`；连续样本封装功耗 **5.53 / 5.51 / 5.56 / 5.56 W**（另一次 5.51–5.56 W），CPU 约 25%；全程 `VIDEOIDLE` AC 3600 s / DC 1800 s、`STANDBYIDLE` AC 600 s / DC 180 s 均未变化；正常关窗后 5 项恢复为 `MIN 100/5`、`MAX 100/100`、`CPMIN/CPMAX 100/100`、`BOOST 2/2`，随后独立负载实测封装回升到 **28.91 W**，确认硬件性能已恢复。
- **强杀恢复实测**：5 W 限制生效时强杀进程 → 备份保留、方案残留 20/25/0；把目标关闭后重新启动 → 日志出现“检测到上次异常退出残留的处理器限制档：已恢复…”，5 项回到基线、备份删除，独立负载实测封装回升至 26.12 W，活动方案未变。

### 3.2 NPU 活跃进程 EcoQoS（辅旋钮）

- API：`OpenProcess(PROCESS_SET_INFORMATION)` + `SetProcessInformation(ProcessPowerThrottling=4)`，结构 `PROCESS_POWER_THROTTLING_STATE { Version=1, ControlMask=1, StateMask=1 }`。
- 目标进程：每个 tick 通过 PDH `\GPU Engine(*)\Utilization Percentage` 中 NPU 活动实例（`engtype_neural` 或独立 NPU 适配器上的 `engtype_compute`）解析 PID，仅对存在 NPU 活动实例的进程施加；退出时对所有已施加进程恢复 EcoQoS off。
- 已在真机验证 `EcoQoS` 字段为 `true`。

### 3.3 软件功耗目标（数值 W，如 5.0 W）

- 不是硬件寄存器限幅：目标与实测 RAPL 封装功耗比较，`package_power_w > target + 0.15` 即判定超限并自动降档，`source` 追加 `+power_target` 并告警；配置项 `power_target_w`（0 关闭，0.5–45.0 W，0.1 W 步进），界面、总览策略卡、日志与快照均如实标注 `hardware_writable:false`。
- **关键实测（2026-12-31，Core Ultra 7 256V / 8 核 / 卓越性能方案）**：
  - 系统默认 `PERFBOOSTMODE=2`（激进睿频）时，`PROCTHROTTLEMAX=50%` 会被睿频抬高而基本失效（4 workers CPU 满载约 27.5 W），这是早期 5 W 目标几乎无效、且同配置时好时坏（5.3–18.7 W 双峰）的根因。
  - 关闭睿频（`PERFBOOSTMODE=0`）后最大状态/核心上限才真正生效：最大状态 100% + 全核约 10.4 W；最大状态 20% + 核心上限 25%（约 2/8 核）约 5.5 W；最大状态 15% + 核心上限 15%（约 1 核）约 3.8 W；限制睿频（`PERFBOOSTMODE=1`）最大状态 60–80% 约 24.1–24.8 W。
  - 真机端到端（当前 app-image，5 W 目标，4 线程自旋负载）：封装功耗连续样本 **5.53 / 5.51 / 5.56 / 5.56 W**，CPU 约 25%，`target_enforcing=true`；活动方案始终为原「卓越性能」，显示/睡眠项未变。
- 实现：超目标显著时按目标选择处理器限制档（`CpuCapProfile`），只向当前原电源方案的处理器子组写入上述 5 项（仅原有 AC/DC 通道），同方案重新激活使其立即生效并逐项回读校验；备份落盘 `cpu_cap_backup.json`，在目标回落到 **75% 以下连续 3 次**、关闭目标或退出时写回原值 + 校验 + 删除备份。不切方案、不写叠加层、不改任何非处理器设置。详见 3.1。
- 档位映射（按目标到实测档位的距离最近选择，等距取更低档）：实测档位 3.8 / 5.5 / 10.4 / 24.1 / 24.8 W 对应 15/15/0、20/25/0、100/100/0、60/100/1、80/100/1，分界约 **4.65 / 7.95 / 17.25 / 24.45 W**。例如 24.5–29 W 选 24.1 W 档、29.1–45 W 选 24.8 W 档。
- 局限：系统处于空闲/轻载时封装功耗可能本就低于目标（不会强行拉高）；极端 NPU 持续满载时，处理器限制档无法约束 NPU 功耗，面板会如实显示超目标与实测 W，不伪造硬件限幅。

### 3.4 模型推理设备：Intel NPU（OpenVINO EP）

- ONNX Runtime 1.24.1 官方 OpenVINO 包提供 `OpenVINOExecutionProvider`，`device_type="NPU"` 可把 GRU ONNX 图编译到 AI Boost NPU 并推理；Python 与 Rust（ort 2.0.0-rc.15 `api-24` + `openvino` feature）均实测成功，`EXECUTION_DEVICES` 为 NPU。
- 随包精简运行库 11 个 DLL（约 40 MB）；启动时用 `SetDllDirectoryW` 指向安装目录，优先 NPU 编译，失败回退 CPU 单线程并在界面标注真实设备。
- **为什么 NPU 利用率常显示 0.00%**：GRU 策略模型每采样周期（默认约 1–3 s）只推理一次，单次在 NPU 上约 **1.4–1.7 ms**（模型页显示“最近单次推理”与“模型推理累计”次数），占空比不足 0.2%，PDH 平均利用率四舍五入即 0.00%–0.09%；这不代表推理跑在 GPU——应用未安装/未启用任何 GPU 推理插件，GPU 3D 占用主要来自界面合成渲染。持续 NPU 负载（如 `scripts\test-npu.ps1` 压测）或占用进程探针下，NPU 引擎计数可读到约 40%–56%。

### 3.5 其他被否决/未采用

- Intel IGCL：仅 GPU，不适用于 NPU。
- Intel DTT / IPF：无 NPU 参与者。
- 直接写 MSR/PMT：需要内核驱动与未公开寄存器定义，安全与可维护性不可接受。
- 第三方内核驱动（PawnIO/WinRing0）：本机未安装，且引入内核依赖与许可/安全负担，不采用。

## 4. 版本与兼容性

- 仅支持 Windows 10/11 x64。
- 没有 NPU 的机器：真实后端仍能读取 CPU/RAPL 功耗/温度（缺失项显示 N/A），模型自动回退 CPU EP 单线程并标注，也可切到 `mock` 后端演示智能调节与模型。
- 应用自身的 JVM 运行时用 `jlink` 精简（`java.base,java.desktop,java.logging,java.xml,java.prefs,java.naming,jdk.unsupported,jdk.crypto.ec,jdk.zipfs`），随包分发 ONNX Runtime 1.24.1 OpenVINO EP + 精简 OpenVINO NPU 运行库（win-x64，11 个 DLL，约 40 MB）。
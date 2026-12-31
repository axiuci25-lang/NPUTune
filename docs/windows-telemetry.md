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

### 3.1 Windows 电源模式叠加层（主旋钮）

- API：`PowrProf.dll` 的 `PowerSetActiveOverlayScheme` / `PowerGetActiveOverlayScheme`。
- 内置叠加层 GUID：
  - 最佳能效 `961cc777-2547-4f9d-8174-7d86181b8a7a`
  - 平衡 `00000000-0000-0000-0000-000000000000`
  - 最佳性能 `ded574b5-45a0-4f42-8737-46345c09c238`
- **关键实测**：当活动基础电源方案为「卓越性能」(`E9A42B02-D5DF-448D-AA00-03F14749EB61`) 时，`PowerSetActiveOverlayScheme` 返回 `ERROR_SUCCESS` 但 `PowerGetActiveOverlayScheme` 仍是全零——叠加层根本不生效；只有基础方案为「平衡」(`381b4222-f694-41f0-9685-ff5bb260df2e`) 时叠加层才真正作用于处理器/设备能效。
- **副作用与恢复**：Windows 还会在从内置「卓越性能」切到「平衡」后**删除**该方案（`PowerSetActiveScheme` 返回 50）。因此实现中：
  1. 需要调档时若基础方案不是平衡，先 `PowerSetActiveScheme(平衡)` 再设置叠加层；
  2. 记录用户原始基础方案 GUID 与原始叠加层 GUID；
  3. 退出（或切回手动/关闭智能？——仅在进程退出时）先恢复原叠加层，再切回原基础方案；
  4. 若原方案已不存在，则尝试 `PowerDuplicateScheme(原 GUID)` 或使用内置模板 GUID 重建副本后激活，最后兜底平衡；
  5. 面板 notes 与「功耗档位控制」说明中明确告知「已临时把基础电源方案切到“平衡”承载叠加层；退出后自动恢复原方案」。
- 实测：切换 1 档后基础方案变平衡、effective overlay = best-power-efficiency；切 5 档后为 best-performance；恢复后回到用户原方案（本机为重建的卓越性能副本 `761ebef3-3f24-4f26-902d-c21c7486902e`）且叠加层归零。

### 3.2 NPU 活跃进程 EcoQoS（辅旋钮）

- API：`OpenProcess(PROCESS_SET_INFORMATION)` + `SetProcessInformation(ProcessPowerThrottling=4)`，结构 `PROCESS_POWER_THROTTLING_STATE { Version=1, ControlMask=1, StateMask=1 }`。
- 目标进程：每个 tick 通过 PDH `\GPU Engine(*)\Utilization Percentage` 中 NPU 活动实例（`engtype_neural` 或独立 NPU 适配器上的 `engtype_compute`）解析 PID，仅对存在 NPU 活动实例的进程施加；退出时对所有已施加进程恢复 EcoQoS off。
- 已在真机验证 `EcoQoS` 字段为 `true`。

### 3.3 软件功耗目标（数值 W，如 5.0 W）

- 不是硬件寄存器限幅：目标与实测 RAPL 封装功耗比较，`package_power_w > target + 0.15` 即判定超限并自动降档，`source` 追加 `+power_target` 并告警；配置项 `power_target_w`（0 关闭，0.5–45.0 W，0.1 W 步进），界面、总览策略卡、日志与快照均如实标注 `hardware_writable:false`。
- 局限：系统处于空闲/轻载时封装功耗可能本就低于目标（不会强行拉高）；极端 NPU 持续满载时，降档只能影响系统能效倾向，无法保证封装功耗压到 5 W。

### 3.4 模型推理设备：Intel NPU（OpenVINO EP）

- ONNX Runtime 1.24.1 官方 OpenVINO 包提供 `OpenVINOExecutionProvider`，`device_type="NPU"` 可把 GRU ONNX 图编译到 AI Boost NPU 并推理；Python 与 Rust（ort 2.0.0-rc.15 `api-24` + `openvino` feature）均实测成功，`EXECUTION_DEVICES` 为 NPU。
- 随包精简运行库 11 个 DLL（约 40 MB）；启动时用 `SetDllDirectoryW` 指向安装目录，优先 NPU 编译，失败回退 CPU 单线程并在界面标注真实设备。

### 3.5 其他被否决/未采用

- Intel IGCL：仅 GPU，不适用于 NPU。
- Intel DTT / IPF：无 NPU 参与者。
- 直接写 MSR/PMT：需要内核驱动与未公开寄存器定义，安全与可维护性不可接受。
- 第三方内核驱动（PawnIO/WinRing0）：本机未安装，且引入内核依赖与许可/安全负担，不采用。

## 4. 版本与兼容性

- 仅支持 Windows 10/11 x64。
- 没有 NPU 的机器：真实后端仍能读取 CPU/RAPL 功耗/温度（缺失项显示 N/A），模型自动回退 CPU EP 单线程并标注，也可切到 `mock` 后端演示智能调节与模型。
- 应用自身的 JVM 运行时用 `jlink` 精简（`java.base,java.desktop,java.logging,java.xml,java.prefs,java.naming,jdk.unsupported,jdk.crypto.ec,jdk.zipfs`），随包分发 ONNX Runtime 1.24.1 OpenVINO EP + 精简 OpenVINO NPU 运行库（win-x64，11 个 DLL，约 40 MB）。
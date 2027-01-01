# 测试与验证指南

本文档说明 NPUTune 0.3.x 的自动化测试分层、回归脚本、功耗目标压测方法与本机真机基线。所有脚本均位于 `scripts/`，压测负载位于 `python/load_gen.py`。

## 1. 测试分层

| 层级 | 入口 | 覆盖内容 | 何时运行 |
| --- | --- | --- | --- |
| Rust 核心测试 | `cargo test --release`（或 `scripts\run-regression.ps1` 第 1 步） | 配置/控制器/模型/引擎/后端/RAPL 分类 | 每次改动默认运行 |
| 真机 NPU 推理 | `scripts\test-npu.ps1` | 被默认忽略的 `gru_really_runs_on_intel_npu`：设备字符串、3 次前向、概率归一化 | 有 Intel NPU + OpenVINO 运行库的机器 |
| JNI 冒烟 | `scripts\JniSmoke.java`（`run-regression.ps1` 第 3 步自动编译运行） | 真实 DLL 的初始化/快照/命令校验/退出恢复；`model_runs_on_npu=true` | 每次 release 构建后 |
| MSI 自动化回归 | `scripts\test-msi.ps1` | 静默安装到隔离目录 → 文件/版本/许可校验 → 隔离配置启动 → 功耗目标生效 → 关闭后活动方案不变且处理器设置恢复 → 安装目录 JNI 探针 → 卸载清理 | 出 MSI 前 / 发版前 |
| 功耗目标压测 | `scripts\stress-power-target.ps1` + `python\load_gen.py` | 启动被测版 NPUTune，叠加 CPU/NPU/混合负载，统计封装功耗、超限比例、档位与负载分类分布 | 需要评估 5 W 等目标效果时 |
| 一键回归 | `scripts\run-regression.ps1` | 依次执行以上 4 个必选步骤（可跳过单项）并输出 PASS/FAIL 汇总 | 提交/发布前 |

## 2. 覆盖点说明

### Rust 核心测试（当前 26 passed, 0 failed, 2 ignored）

- **策略与控制器**：区间硬边界、温度墙、负载分类（idle/office/NPU/视频/游戏/编译）、非插电与低电量降档、30 维特征 Softmax 归一化。
- **模型**：GRU 骨干前向、在线微调只更新最后一层、手动强反馈、自动弱反馈、持久化与重置、输入维度校验、ONNX 内嵌初始化层有效性。
- **引擎与配置**：mock 端到端、无模型告警回退、温度墙、`sample_interval_setting_accepts_full_ui_range`（250–300000 ms 设置边界，300001/249 拒绝）、`power_target_command_validates_persists_and_logs`（5.0 W 接受并持久化、`hardware_writable=false`、0.1/45.1 W 拒绝、0.5 W 触发降档/告警/日志、0 关闭）。
- **后端与 RAPL**：RAPL 实例按域后缀分类，避免把 DRAM 当封装功耗；`engine_tests` 覆盖 GPU Engine 实例名解析（`engine_key` 不含 PID）与 NPU 引擎判定（支持 `engtype_neural` 与非 GPU 适配器上的 `engtype_compute`）；`backup_tests::cpu_backup_roundtrip_and_guid_text` 验证处理器备份 JSON 往返、GUID 文本序列化以及篡改文件中的非处理器设置（如 `VIDEOIDLE`）会被丢弃。
- **告警冷却与插件清单**：`power_target_alert_cooldown_ignores_varying_readings` 与 `alert_cooldown_key_normalizes_varying_numbers` 验证读数/档位数字变化不会生成新冷却键（30/60 秒内同类超限/高温告警只记一条），不同来源仍分别记录；`manifest_declares_software_power_target_and_processor_cap` 断言插件清单声明 `control:processor_cap`、`control:software_power_target` 且不再声明 `control:power_overlay`。
- **快照一致性**：`Engine.applied_source` 让快照 `level.source` 与 JSONL 日志都带上 `+power_target` 后缀（此前日志正确、快照缺失，由新测试暴露并修复）；5 档满血时断言 `knobs.cpu_cap/level_cap` 为空。
- **两个 ignored 真机用例**：`backend::windows::real_tests::real_backend_smoke`（只写当前方案处理器 5 项并恢复；断言活动方案 GUID 不变、亮度/VIDEOIDLE/睡眠以及其余所有子设置逐项不变、备份创建后删除）与 `model::tests::gru_really_runs_on_intel_npu`（真机 NPU 前向），由专用脚本在真机运行。

### 真机 NPU 推理（scripts/test-npu.ps1）

检查运行库 11 个必需 DLL（`onnxruntime.dll`、`onnxruntime_providers_openvino.dll`、`onnxruntime_providers_shared.dll`、`openvino.dll`、`openvino_intel_npu_plugin.dll`、`openvino_onnx_frontend.dll`、`openvino_ir_frontend.dll`、`tbb12.dll`、`tbbbind_2_5.dll`、`tbbmalloc.dll`、`tbbmalloc_proxy.dll`），设置 `NPUTUNE_ORT_DLL` 后运行 ignored 测试，要求输出包含 `PolicyModel device = NPU · OpenVINO NPU 插件（AI Boost）` 且 `test result: ok. 1 passed`。

### JNI 冒烟（scripts/JniSmoke.java）

断言：`init_ok=true`、`snapshot_backend_real=true`、`snapshot_has_model=true`、`cmd_ok=true`、`processor_cap_off=true`（手动 5 档不施加处理器限制档）、`bad_rejected=true`、`smart_ok=true`、`target_5w_ok=true`、`bad_target_rejected=true`、`target_off_ok=true`、`hw_readonly=true`、`shutdown=.*"ok":true`，并在非 `-AllowCpuFallback` 下要求 `model_runs_on_npu=true`。同时检查退出后活动电源方案 GUID 与运行前一致。

### MSI 自动化回归（scripts/test-msi.ps1）

1. 要求本机没有已安装的 NPUTune 同版本（Windows Installer 同 ProductCode/版本重复安装会返回 1638）。
2. `msiexec /i ... /qn /norestart INSTALLDIR=build\msi_regression_install` 静默安装。
3. 校验 exe `ProductVersion=0.3.2`、12 个 DLL（核心 + 11 个 NPU 运行库）、`nputune-app.jar`、`licenses\LICENSE`、`licenses\ThirdPartyNotices.txt`。
4. 使用隔离 `%APPDATA%`，写入 `{minimize_to_tray:false, sample_interval_ms:500, power_target_w:0.5, theme:'dark', autostart:false}` 后启动。
5. 60 秒内轮询 `nputune.jsonl`，要求出现 `source=model+power_target`、`power_target_exceeded=true`、`level<=4`、实测封装功耗 >0.65 W（0.5 W 目标在空闲/轻载下也必然超限，作为确定性断言）。
6. 轮询等待主窗口出现（最多 15 秒，避免日志首个采样早于窗口创建完成），调用 `CloseMainWindow()` 正常退出，确认进程消失、活动电源方案 GUID 保持为运行前同一方案、处理器 5 项恢复为运行前快照且不残留 `cpu_cap_backup.json`。
7. 用安装目录的 jar/DLL 编译运行 `JniSmoke.java`，断言全部通过（非 `-AllowCpuFallback` 时 `model_runs_on_npu=true`）。
8. 卸载并确认安装目录与卸载项清理干净；`finally` 中兜底结束进程，若回归失败则用运行前的处理器 5 项快照写回并重新激活方案，避免异常中断留下限频残留，再清理隔离目录。

> 测试结束不会自动装回默认安装；如本机需要保留默认安装，请重新运行 `msiexec /i dist\NPUTune-0.3.2.msi /qn /norestart`。

### 功耗目标压测（scripts/stress-power-target.ps1 + python/load_gen.py）

- 启动可执行文件（优先 `-ExePath`，否则 `%LOCALAPPDATA%\NPUTune\NPUTune.exe`，再否则 `dist\app-image\NPUTune\NPUTune.exe`），使用隔离 `%APPDATA%` 与指定 `power_target_w`、`sample_interval_ms`。
- 等待日志出现 `source` 含 `model` 且 `power_target_w` 等于目标值的采样后，启动 Python 负载：
  - `cpu`：多个进程做整数/浮点混合忙循环；
  - `npu`：自动生成 12 层 64 通道 3×3 Conv+ReLU ONNX 网络（IR 10 / opset 17），在 OpenVINO Execution Provider（`device_type=NPU`）连续推理；
  - `mixed`：NPU 会话编译预热完成后同时启动 CPU 忙循环与 NPU 推理，使两路负载重叠。
- 负载期间解析 JSONL 采样，输出 `build\stress\run-<yyyyMMdd-HHmmss>\`：
  - `samples.jsonl`：本次运行完整采样日志副本；
  - `summary.json`：机器可读统计；
  - `summary.txt`：人类可读报告；
  - `load_stdout.log` / `load_stderr.log`：负载输出；
  - `appdata\NPUTune\config.json` 与日志：隔离配置现场。
- `python/load_gen.py` 会自动把 `NPUTUNE_ORT_RUNTIME`、`ORT_RUNTIME_DIR` 或仓库 `build\ort_npu_runtime` 加入 DLL 搜索目录（`openvino.dll` 等 provider 依赖），无需手动改 PATH。

压测统计字段：窗口内样本数、持续时间、`package_power_w` 的 min/p50/avg/p95/max、超目标样本数与占比、超限时的平均/最大超出量、功耗目标强制生效样本数与占比（`power_target_enforcing`）、处理器限制档分布（`cpu_cap`：max%/cores%/boost 模式）、CPU/NPU 利用率均值、温度均值/最大值、档位分布（L1–L5）、负载分类分布、决策来源分布。

> **重要**：W 数值是软件策略目标，不是硬件寄存器限幅。5 W 档会关闭睿频、限制最大状态 20% 与核心上限 25%（约 2/8 核），本机 4 线程 CPU 满载实测 5.51–5.56 W（目标回落到 75% 以下连续 3 次才解除）；但极端 NPU 满载或平台底噪高于目标时封装功耗仍会高于目标，报告如实记录。`-FailIfAvgExceeds` 只在需要机器门槛检查时使用，满载下失败不代表程序异常。

## 3. 环境准备

默认工具路径与 `scripts\build.ps1` 一致，可用环境变量覆盖：

| 变量 | 默认 | 说明 |
| --- | --- | --- |
| `JDK21_HOME` | `%USERPROFILE%\DoubaoWork\tools\jdk21\jdk-21.0.13.1+2` | JDK 21（`javac`/`java`） |
| `RUST_BIN` | `%USERPROFILE%\.rustup\toolchains\stable-x86_64-pc-windows-gnu\bin` | Rust GNU 工具链 |
| `MINGW_BIN` | `%USERPROFILE%\DoubaoWork\tools\winlibs_mgw\mingw64\bin` | MinGW-w64（链接 DLL 用） |
| `ORT_RUNTIME_DIR` / `NPUTUNE_ORT_DLL` | `build\ort_npu_runtime\` | ONNX Runtime 1.24.1 OpenVINO EP 精简运行库 |
| `NPUTUNE_TOOLS` | `%USERPROFILE%\DoubaoWork\tools` | WiX / JDK / MinGW 等工具根目录 |
| `NPUTUNE_PYTHON` | `python`（PATH 中） | 压测负载解释器 |

压测负载依赖：`onnx`、`numpy`、`onnxruntime`（需含 OpenVINO EP；本机为 onnxruntime 1.24.1、onnx 1.24.0、numpy）。NPU 模式还要求 Intel NPU 驱动与 `build\ort_npu_runtime\openvino_intel_npu_plugin.dll` 等运行库。

## 4. 常用命令

```powershell
# 1) 全量构建（cargo test → cargo build → gradle fatJar → app-image → MSI）
pwsh -NoProfile -File scripts\build.ps1

# 2) 跳过测试快速重建（用于只更新 DLL/JAR/MSI）
pwsh -NoProfile -File scripts\build.ps1 -SkipTests

# 3) 一键回归（默认要求本机未安装 NPUTune）
pwsh -NoProfile -File scripts\run-regression.ps1
#    修改源码后重新构建再回归：
pwsh -NoProfile -File scripts\run-regression.ps1 -Rebuild
#    只跑核心 + NPU + JNI，不跑 MSI：
pwsh -NoProfile -File scripts\run-regression.ps1 -SkipMsi
#    无 NPU 机器放宽 NPU 断言：
pwsh -NoProfile -File scripts\run-regression.ps1 -AllowCpuFallback -SkipMsi
#    指定 MSI 路径 / 保留测试安装：
pwsh -NoProfile -File scripts\run-regression.ps1 -MsiPath dist\NPUTune-0.3.2.msi -KeepMsiInstall

# 4) 单独跑真机 NPU 推理
pwsh -NoProfile -File scripts\test-npu.ps1
pwsh -NoProfile -File scripts\test-npu.ps1 -AllowCpuFallback

# 5) 单独跑 MSI 回归（先卸载已安装的同版本 NPUTune）
pwsh -NoProfile -File scripts\test-msi.ps1
pwsh -NoProfile -File scripts\test-msi.ps1 -KeepInstalled

# 6) 功耗目标压测
pwsh -NoProfile -File scripts\stress-power-target.ps1 -Mode cpu   -Seconds 60 -PowerTargetW 5 -CpuWorkers 4
pwsh -NoProfile -File scripts\stress-power-target.ps1 -Mode npu   -Seconds 60 -PowerTargetW 5
pwsh -NoProfile -File scripts\stress-power-target.ps1 -Mode mixed -Seconds 60 -PowerTargetW 5 -CpuWorkers 4
#    指定被测 exe / 采样间隔 / 严格门槛：
pwsh -NoProfile -File scripts\stress-power-target.ps1 -Mode npu -Seconds 30 -PowerTargetW 5.0 -SampleIntervalMs 500 -ExePath dist\app-image\NPUTune\NPUTune.exe -FailIfAvgExceeds
```

### run-regression.ps1 参数

| 参数 | 作用 |
| --- | --- |
| `-Rebuild` | 先执行 `scripts\build.ps1 -SkipTests` 更新 DLL/JAR/app-image/MSI |
| `-SkipCore` / `-SkipNpu` / `-SkipJni` / `-SkipMsi` | 跳过对应步骤并记为 SKIP |
| `-AllowCpuFallback` | 放宽 NPU 强断言（非 NPU 机器或临时降级验证） |
| `-MsiPath <path>` | 指定待验证 MSI（默认 `dist\NPUTune-0.3.2.msi`） |
| `-KeepMsiInstall` | MSI 回归后保留隔离安装目录 |

## 5. 本机真机基线（2026-12-31）

环境：Windows 11 x64，Intel Core Ultra 7 256V（Arc 核显 + Intel AI Boost NPU 8086:643E），ONNX Runtime 1.24.1 + OpenVINO EP 运行库在 `build\ort_npu_runtime\`。

| 检查项 | 结果 |
| --- | --- |
| `cargo test --release` | **26 passed, 0 failed, 2 ignored**（耗时约 1.0s） |
| `scripts/test-npu.ps1` | **PASS**：`PolicyModel device = NPU · OpenVINO NPU 插件（AI Boost）`，`1 passed` |
| 真机后端 ignored 冒烟（`real_backend_smoke`） | **PASS**：1 档写入 5 项并回读一致；退出恢复基线；活动方案 GUID 不变；显示/息屏/睡眠等其它全部子设置逐项不变；备份创建后删除 |
| 端到端真机 app-image（5 W 目标，4 线程满载） | 活动方案始终 `82948b79-…`（卓越性能）；`VIDEOIDLE` AC 3600 s / DC 1800 s、`STANDBYIDLE` AC 600 s / DC 180 s 全程未变；封装功耗 5.53 / 5.51 / 5.56 / 5.56 W；退出后独立负载回升 28.91 W；强杀恢复实测回升 26.12 W |
| JNI 冒烟（真实 DLL + 运行库） | **PASS**：`model_runs_on_npu=True`、`processor_cap_off=true`，`set_power_target 5.0` 接受且 `hardware_writable=false`，退出后活动方案 GUID 不变 |
| `scripts/test-msi.ps1`（v0.3.2 安装包） | **PASS**：安装 0.3.2 → 12 DLL/许可 → 目标 0.5 W 生效（`source=model+power_target`、`level=1`、实测 3.45 W）→ 窗口关闭后活动方案未切换、处理器 5 项恢复、无备份残留 → JNI NPU 断言 → 卸载清理 |
| `scripts/run-regression.ps1`（v0.3.2 MSI） | **ALL PASS**：4 项全过（`build\regression_v032b.log`） |
| 压测 cpu（v0.3.1 旧构建，15s，4 workers，5 W 目标，500ms 采样） | 32 样本；封装功耗 avg **29.43 W**（min 9.58 / max 32.95）；CPU 均值 52.1%；超目标 100%；档位 L1 |
| 压测 cpu（旧工作区构建，12s × 2 + 10s × 1，4 workers，5 W 目标，500ms 采样） | 20 / 28 / 23 样本；封装功耗 avg **5.50 W / 5.49 W / 5.51 W**（min 3.91–5.30 / max 5.68–5.72 / p95 5.64–5.71）；`power_target_enforcing` 100%；限制档 `max20%/cores25%/boost0` 全程生效；CPU 均值 24.6–25.3%；v0.3.2 端到端复测见上方 5.51–5.56 W（报告 `build\stress\run-20261231-154016`、`run-20261231-154148`、`run-20261231-154547`） |
| 压测 npu（v0.3.1 旧构建，10s，5 W 目标，500ms 采样） | 24 样本；封装功耗 avg **14.05 W**（min 8.41 / max 20.40）；NPU 利用率均值 **40.1%**；CPU 均值 15.3%；负载分类 npu=19/office=5；超目标 100%；档位 L1 |

> 压测数字说明：v0.3.1 时代 5 W 软件目标仅把档位压到 L1，实际 CPU 满载仍接近 ~29 W；v0.3.2 改为当前方案处理器限制档（关闭睿频是让最大状态真正生效的关键）后，CPU 满载平均封装从 ~29 W 降到 ~5.5 W，且不切方案、不改睡眠/息屏/亮度。NPU 连续推理仍有无法用 CPU 电源设置约束的 NPU/平台底噪，界面与报告如实显示实测 W，不伪造结果。NPU 利用率在修复 PDH 引擎类型映射后可正确读到 ~40%；策略 GRU 单次仅 1.3–1.7 ms/周期，因此空闲时面板常显示 0.00%–0.12%。

## 6. 回归驱动修复的问题

| 问题 | 修复 |
| --- | --- |
| 快照 `level.source` 缺少 `+power_target`，与 JSONL 日志不一致 | `Engine` 新增 `applied_source` 字段，`tick()` / `set_manual_level()` / `level_source()` 统一维护；新增 `power_target_command_validates_persists_and_logs` 断言 |
| 本机 NPU 利用率始终 0：PDH 将 AI Boost 暴露为独立适配器上的 `engtype_compute`，代码只匹配 `engtype_neural`；且 `engine_key` 含 PID，导致多进程同引擎被拆开而非累加 | 先识别带 `3d` 引擎的 GPU 适配器，再把非 GPU 适配器上的 `compute` 与 `neural` 一并计为 NPU；`engine_key` 去掉 PID 后按 `(适配器+引擎)` 累加，`per_pid` 按进程统计；新增 `engine_tests` 两条单测 |
| 功耗超限/高温告警每个采样周期重复刷屏：冷却键取消息前 24/28 个字符，而消息前缀含每次变化的实测瓦数/温度/档位数字，冷却失效 | 新增 `alert_cooldown_key()` 去掉数字与 `.`/`-`/`+` 后截断，作为引擎 30 秒与插件 60 秒冷却键；新增两条单测验证变化读数同键、不同消息不同键 |
| 插件卡「能力」「可控旋钮」缺失 0.3.0 的软件功耗目标与处理器电源子设置，与架构文档不一致；NPU 活跃进程副标题仍写仅 `engtype_neural` | 清单补 `control:software_power_target`、处理器限制能力与「软件功耗目标（0.5–45.0 W，0.1 W 步进）」旋钮并加单测；界面副标题/空态文案同步 `engtype_neural` 或 NPU 适配器 `engtype_compute` |
| 旧版为承载叠加层临时把电源方案切到「平衡」并复制/回写 135 项子设置，导致用户睡眠/息屏被改，且正常退出时直流 `CPMINCORES` 25%→100% 漂移、强杀后残留被当原值 | 彻底移除叠加层/切方案/135 项复制路径；只写当前活动方案的处理器 5 项 → 同方案激活 → 逐项回读校验；原值备份落盘，正常退出/解除/关闭目标写回并删除，强杀后下次启动自动恢复残留备份 |

## 7. 故障排查

- **MSI 回归报 1638 / 检测到已安装 NPUTune**：先卸载现有 0.3.2（设置 → 应用，或 `msiexec /x {产品码} /qn /norestart`），并确认没有运行中的 `NPUTune.exe`。
- **MSI 回归后默认安装消失**：回归脚本会卸载隔离测试安装，这是预期行为；重新运行 `msiexec /i dist\NPUTune-0.3.2.msi /qn /norestart` 即可装回默认位置。
- **NPU 测试失败**：确认 `build\ort_npu_runtime\` 有 11 个必需 DLL（尤其 `openvino_intel_npu_plugin.dll` 与 TBB），确认设备管理器中有 Intel AI Boost NPU 且驱动正常；临时无 NPU 验证可加 `-AllowCpuFallback`。
- **压测时 Python 报 `Unsupported model IR version: 14` 或缺少 `openvino.dll`**：`load_gen.py` 已固定 `ir_version=10` 并自动挂载运行库目录；若仍报缺 DLL，确认 `build\ort_npu_runtime\` 完整或设置 `NPUTUNE_ORT_RUNTIME`。
- **强杀/崩溃后处理器设置未恢复**：应用在 `%APPDATA%\NPUTune\cpu_cap_backup.json` 留有原值备份时，下次正常启动会自动写回原值、同方案激活并回读校验；也可确认无 NPUTune 进程后启动一次应用再正常退出。`powercfg /setactive <原GUID>` 只用于让存储值重新生效，不会改写已恢复的值。
- **NPU 利用率显示 0.00%–0.09%**：策略 GRU 每个采样周期只在 NPU 推理约 1.4–1.7 ms，平均占空比极低，四舍五入接近 0 属正常；可在模型页看「模型推理累计 / 最近单次推理」与 OpenVINO NPU 设备标签确认推理在 NPU 上。若持续 NPU 压测期间仍为 0%，检查进程是否确实加载 NPU 插件以及 PDH `GPU Engine(*)\Utilization Percentage` 是否有该适配器实例（`Get-Counter` 可辅助排查）。
- **Rust 测试里 `load model` 报找不到 DLL**：设置 `NPUTUNE_ORT_DLL` 指向 `build\ort_npu_runtime\onnxruntime.dll`，并把 Rust/MinGW `bin` 加入 PATH（`run-regression.ps1` 会自动处理）。

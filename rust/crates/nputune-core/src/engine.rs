//! 引擎：持有配置、后端、插件、日志与告警，按固定周期采样并执行调控。
//! 对外提供 JSON 快照与 JSON 命令，JNI 层只做字符串转发。

use crate::backend::{create_backend, now_ms, Action, Backend, CpuCapProfile, Sample};
use crate::config::Config;
use crate::controller::LoadClass;
use crate::logging::JsonlLogger;
use crate::plugin::{alert_cooldown_key, Alert, NpuPowerPlugin, PluginDecision, PluginManager, PLUGIN_ID};
use crate::APP_VERSION;
use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub struct Engine {
    pub data_dir: PathBuf,
    pub exe_path: String,
    pub cfg: Config,
    backend: Box<dyn Backend>,
    plugins: PluginManager,
    logger: JsonlLogger,
    alerts: VecDeque<Alert>,
    alert_cooldown: std::collections::HashMap<String, u64>,
    last_sample: Option<Sample>,
    last_decision: Option<PluginDecision>,
    last_action: Option<Action>,
    applied_level: u8,
    applied_source: String,
    /// 软件功耗目标是否正在启用分级处理器限制档（关睿频/限核/最大状态）；带迟滞避免反复切换
    power_target_cap_active: bool,
    /// 处于限制档状态时连续低于释放阈值的采样次数（连续 2 次才解除）
    power_target_below_ticks: u8,
    tick_count: u64,
    last_tick_ms: u64,
    started_ms: u64,
    #[allow(dead_code)]
    ort_dll: Option<PathBuf>,
    warnings: Vec<String>,
}

fn resolve_ort_dll(data_dir: &Path, exe_path: &str) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(p) = std::env::var("NPUTUNE_ORT_DLL") {
        candidates.push(PathBuf::from(p));
    }
    // 核心 DLL 自身所在目录：jpackage 启动器下 ProcessHandle 拿到的 exe 路径可能为空，
    // 而 nputune_core.dll 与 onnxruntime.dll 始终同目录部署，这里是最可靠的定位方式。
    if let Some(dir) = current_module_dir() {
        candidates.push(dir.join("onnxruntime.dll"));
    }
    if !exe_path.is_empty() {
        if let Some(dir) = Path::new(exe_path).parent() {
            candidates.push(dir.join("onnxruntime.dll"));
            candidates.push(dir.join("runtime").join("onnxruntime.dll"));
            candidates.push(dir.join("..").join("runtime").join("onnxruntime.dll"));
        }
    }
    candidates.push(data_dir.join("onnxruntime.dll"));
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("onnxruntime.dll"));
            candidates.push(dir.join("runtime").join("onnxruntime.dll"));
        }
    }
    if let Ok(dll) = libloading_hint() {
        candidates.push(dll);
    }
    candidates.into_iter().find(|p| p.exists())
}

/// 返回当前模块（nputune_core.dll，或单测时的测试可执行文件）所在目录。
#[cfg(windows)]
fn current_module_dir() -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleExW(flags: u32, addr: *const std::ffi::c_void, out: *mut isize) -> i32;
        fn GetModuleFileNameW(module: isize, buf: *mut u16, size: u32) -> u32;
    }
    const FROM_ADDRESS: u32 = 0x0000_0004;
    const UNCHANGED_REFCOUNT: u32 = 0x0000_0002;
    unsafe {
        let mut handle: isize = 0;
        let addr = current_module_dir as *const std::ffi::c_void;
        if GetModuleHandleExW(FROM_ADDRESS | UNCHANGED_REFCOUNT, addr, &mut handle) == 0 {
            return None;
        }
        let mut buf = vec![0u16; 1024];
        let n = GetModuleFileNameW(handle, buf.as_mut_ptr(), buf.len() as u32) as usize;
        if n == 0 || n >= buf.len() {
            return None;
        }
        let path = PathBuf::from(OsString::from_wide(&buf[..n]));
        path.parent().map(|p| p.to_path_buf())
    }
}

#[cfg(not(windows))]
fn current_module_dir() -> Option<PathBuf> {
    None
}

/// 开发期：核心 DLL 同级目录若没有 onnxruntime.dll，回退到环境变量 NPUTUNE_ORT_DLL 已处理；
/// 这里不再猜测其他路径，避免把开发机路径写进发布版。
fn libloading_hint() -> Result<PathBuf> {
    if let Ok(p) = std::env::var("NPUTUNE_ORT_DLL") {
        return Ok(PathBuf::from(p));
    }
    Err(anyhow!("no hint"))
}

#[cfg(windows)]
fn apply_autostart(enabled: bool, exe_path: &str) -> Result<()> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    if exe_path.is_empty() {
        return Err(anyhow!("可执行文件路径为空，无法设置开机自启"));
    }
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu.create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run")?;
    if enabled {
        key.set_value("NPUTune", &format!("\"{}\"", exe_path))?;
    } else {
        let _ = key.delete_value("NPUTune");
    }
    Ok(())
}

#[cfg(not(windows))]
fn apply_autostart(_enabled: bool, _exe_path: &str) -> Result<()> {
    Ok(())
}

/// 软件功耗目标：实测 CPU 封装功耗超过目标（留 0.15 W 读数容差）时压低档位。
/// 注意这不是硬件 NPU 功率寄存器限幅——Windows 下 Intel NPU 驱动未开放写入接口；
/// 它通过当前电源方案的处理器限制档、EcoQoS 与矩阵策略把系统往目标方向推。
fn apply_power_target(base: u8, target_w: f32, power_w: Option<f32>) -> (u8, bool) {
    if target_w <= 0.0 {
        return (base, false);
    }
    let Some(p) = power_w else {
        return (base, false);
    };
    if p <= target_w + 0.15 {
        return (base, false);
    }
    let over = p - target_w;
    let lowered = if over > 1.5 {
        1
    } else {
        base.saturating_sub(1).max(1)
    };
    (lowered.min(base).clamp(1, 5), true)
}

/// 是否应在当前读数下启用处理器限制档：超过目标 0.15 W 且超出量显著（0.5 W 或目标 5% 中的较大者）。
fn power_target_cap_trigger(target_w: f32, power_w: f32) -> bool {
    if target_w <= 0.0 || power_w <= target_w + 0.15 {
        return false;
    }
    let over = power_w - target_w;
    over > 0.5_f32.max(target_w * 0.05)
}

/// 按功耗目标选出的软件处理器档位（见 CpuCapProfile 实测说明）。
fn power_target_cap_profile(target_w: f32) -> Option<CpuCapProfile> {
    CpuCapProfile::for_target_w(target_w)
}

/// 释放阈值：功耗回落到目标的 75% 以下（并连续 3 个采样周期）才解除处理器限制档，避免在目标附近或底噪附近来回切换。
/// 例：5 W 目标释放线 3.75 W 低于本机空闲底噪 4–6.5 W，空闲时不会反复「解除→立刻重触发」。
fn power_target_cap_release_threshold(target_w: f32) -> f32 {
    target_w * 0.75
}

impl Engine {
    pub fn new(data_dir: PathBuf, exe_path: String, cfg_override: Option<Config>) -> Self {
        let _ = std::fs::create_dir_all(&data_dir);
        let cfg = cfg_override.unwrap_or_else(|| Config::load(&data_dir));
        let logger = JsonlLogger::new(&data_dir);
        let ort_dll = resolve_ort_dll(&data_dir, &exe_path);
        let mut plugins = PluginManager::new();
        let empty = PathBuf::new();
        plugins.register(Box::new(NpuPowerPlugin::new(&data_dir, ort_dll.as_ref().unwrap_or(&empty))));
        let backend = create_backend(&cfg.backend, &cfg.mock_scenario, &data_dir);
        let started_ms = now_ms();
        let mut warnings = Vec::new();
        if ort_dll.is_none() {
            warnings.push("未找到 onnxruntime.dll：智能策略将回退为纯规则引擎".into());
        }
        Self {
            data_dir,
            exe_path,
            cfg,
            backend,
            plugins,
            logger,
            alerts: VecDeque::new(),
            alert_cooldown: std::collections::HashMap::new(),
            last_sample: None,
            last_decision: None,
            last_action: None,
            applied_level: 3,
            applied_source: "init".into(),
            power_target_cap_active: false,
            power_target_below_ticks: 0,
            tick_count: 0,
            last_tick_ms: 0,
            started_ms,
            ort_dll,
            warnings,
        }
    }

    fn push_alert(&mut self, severity: &str, message: &str, source: &str) {
        let ts = now_ms();
        let key: String = format!("{}:{}", source, alert_cooldown_key(message));
        if let Some(last) = self.alert_cooldown.get(&key) {
            if ts.saturating_sub(*last) < 30_000 {
                return;
            }
        }
        self.alert_cooldown.insert(key, ts);
        self.alerts.push_back(Alert { ts_ms: ts, severity: severity.into(), source: source.into(), message: message.into() });
        while self.alerts.len() > 50 {
            self.alerts.pop_front();
        }
    }

    /// 综合软件功耗目标：返回 (有效档位, 当前是否超目标, 处理器限制档, 是否正在强制限功耗)。
    /// 超过目标且幅度显著时按目标就近选择实测处理器档位（5 W → 关睿频+2 核+最大 20%，约 5.3 W）并压到 1 档；
    /// 带迟滞避免在目标附近振荡。
    fn power_target_decision(
        &mut self,
        base: u8,
        sample: &Sample,
    ) -> (u8, bool, Option<CpuCapProfile>, bool) {
        let target = self.cfg.power_target_w;
        if target <= 0.0 {
            self.power_target_cap_active = false;
            self.power_target_below_ticks = 0;
            return (base, false, None, false);
        }
        let profile = power_target_cap_profile(target);
        let Some(p) = sample.package_power_w else {
            if self.power_target_cap_active {
                return (1, false, profile, true);
            }
            return (base, false, None, false);
        };
        let exceeded = p > target + 0.15;
        if !self.power_target_cap_active {
            if power_target_cap_trigger(target, p) {
                self.power_target_cap_active = true;
                self.power_target_below_ticks = 0;
            }
        } else if p <= power_target_cap_release_threshold(target) {
            self.power_target_below_ticks = self.power_target_below_ticks.saturating_add(1);
            if self.power_target_below_ticks >= 3 {
                self.power_target_cap_active = false;
                self.power_target_below_ticks = 0;
            }
        } else {
            self.power_target_below_ticks = 0;
        }
        if self.power_target_cap_active {
            // 限制档生效期间始终按 1 档 + 处理器限制档压制；是否“超目标”仍如实反映当前读数
            (1, exceeded, profile, true)
        } else if exceeded {
            let (lvl, _) = apply_power_target(base, target, Some(p));
            (lvl, true, None, false)
        } else {
            (base, false, None, false)
        }
    }

    /// 执行一个采样-决策-应用周期
    pub fn tick(&mut self) {
        let tick_start = now_ms();
        let sample = match self.backend.sample() {
            Ok(s) => s,
            Err(e) => {
                self.push_alert("error", &format!("采样失败：{e}"), "backend");
                let mut fallback = self.last_sample.clone().unwrap_or_default();
                fallback.ts_ms = tick_start;
                fallback.notes = vec![format!("采样失败，沿用上次数据：{e}")];
                fallback
            }
        };

        let smart = self.cfg.mode == "smart";
        let decision = match self.plugins.primary_mut() {
            Some(p) => p.tick(&sample, &self.cfg, smart),
            None => PluginDecision {
                level: self.cfg.manual_level,
                source: "none".into(),
                heuristic_level: self.cfg.manual_level,
                model_suggested: None,
                model_status: None,
                alerts: vec![],
            },
        };
        for a in &decision.alerts {
            self.push_alert(&a.severity, &a.message, &a.source);
        }

        let (mut level, mut source) = if smart {
            (decision.level.clamp(self.cfg.min_level, self.cfg.max_level), decision.source.clone())
        } else {
            (self.cfg.manual_level.clamp(1, 5), "manual".to_string())
        };
        // 软件功耗目标（数值上限，如 5.0 W）：超过目标时降档；幅度显著时在原方案上按目标启用
        // 分级处理器限制档（5 W → 关睿频 + 核心 25% + 最大状态 20%，实测满载约 5.3 W）。
        // 不改变用户保存的手动档位本身。
        let (target_level, target_exceeded, cpu_cap, target_enforcing) =
            self.power_target_decision(level, &sample);
        if target_enforcing || target_exceeded {
            level = if smart { target_level.max(self.cfg.min_level) } else { target_level };
            source = format!("{source}+power_target");
            if target_exceeded {
                if let Some(p) = sample.package_power_w {
                    let cap_note = if let Some(profile) = cpu_cap {
                        format!(
                            "并启用处理器限制档（{}，实测 4 核 CPU 满载约 {:.1} W）；NPU 满载或平台底噪高于目标时仍可能超出",
                            profile.label(),
                            profile.expected_full_load_w()
                        )
                    } else {
                        "；Windows 不支持写入 NPU 硬功耗上限，极端 NPU 负载仍可能高于目标".to_string()
                    };
                    self.push_alert(
                        "warn",
                        &format!(
                            "封装功耗 {:.2} W 超过目标 {:.2} W，已降至 {} 档{}",
                            p, self.cfg.power_target_w, level, cap_note
                        ),
                        "power_target",
                    );
                }
            }
        }
        self.applied_level = level;
        self.applied_source = source.clone();
        let action = Action::from_level_with_cpu_cap(level, cpu_cap);
        if let Err(e) = self.backend.apply(&action) {
            self.push_alert("error", &format!("应用档位 {level} 失败：{e}"), "backend");
        }
        // 后端事件（如电源子设置复制 / 退出恢复）始终写入日志，便于事后核对
        self.flush_backend_events();

        if self.cfg.log_samples {
            self.logger.append(&json!({
                "ts": tick_start,
                "backend": self.backend.name(),
                "mode": self.cfg.mode,
                "level": level,
                "source": source,
                "npu_util_pct": sample.npu_util_pct,
                "package_power_w": sample.package_power_w,
                "cores_power_w": sample.cores_power_w,
                "graphics_power_w": sample.graphics_power_w,
                "dram_power_w": sample.dram_power_w,
                "temp_c": sample.temp_c,
                "cpu_util_pct": sample.cpu_util_pct,
                "gpu_3d_pct": sample.gpu_3d_pct,
                "video_codec_pct": sample.video_codec_pct,
                "load_class": LoadClass::from_sample(&sample).key(),
                "on_ac": sample.on_ac,
                "battery_pct": sample.battery_pct,
                "ecoqos": action.ecoqos,
                "power_target_w": self.cfg.power_target_w,
                "power_target_exceeded": target_exceeded,
                "power_target_enforcing": target_enforcing,
                "cpu_cap_max_pct": cpu_cap.map(|c| c.max_pct),
                "cpu_cap_cores_pct": cpu_cap.map(|c| c.cores_pct),
                "cpu_cap_boost_mode": cpu_cap.map(|c| c.boost_mode),
                "cpu_cap": cpu_cap,
                "level_cap": action.level_cap,
            }));
        }

        self.last_action = Some(action);
        self.last_sample = Some(sample);
        self.last_decision = Some(decision);
        self.tick_count += 1;
        self.last_tick_ms = tick_start;

        // 防日志无限增长
        if self.alerts.len() > 50 {
            while self.alerts.len() > 50 {
                self.alerts.pop_front();
            }
        }
    }

    fn level_source(&self) -> (u8, String) {
        (self.applied_level, self.applied_source.clone())
    }

    pub fn snapshot(&self) -> Value {
        let sample = self.last_sample.clone().unwrap_or_default();
        let (level, source) = self.level_source();
        let action = self.last_action.clone().unwrap_or_else(|| Action::from_level(level));
        let model_status = self.last_decision.as_ref().and_then(|d| d.model_status.clone());
        let heuristic = self.last_decision.as_ref().map(|d| d.heuristic_level).unwrap_or(self.cfg.manual_level);
        let model_suggested = self.last_decision.as_ref().and_then(|d| d.model_suggested);

        let processes: Vec<Value> = sample
            .npu_processes
            .iter()
            .map(|p| json!({"pid": p.pid, "name": p.name, "util_pct": p.util_pct}))
            .collect();
        let load = LoadClass::from_sample(&sample);

        json!({
            "ts": now_ms(),
            "version": APP_VERSION,
            "backend": self.backend.name(),
            // 界面历史曲线按 tick 去重，ts 只用于日志/展示
            "tick": self.tick_count,
            "sample_ts": sample.ts_ms,
            "last_tick_ms": self.last_tick_ms,
            "started_ms": self.started_ms,
            "npu": {
                "present": sample.npu_present,
                "util_pct": sample.npu_util_pct,
                "power_w": sample.npu_power_w,
                "freq_mhz": sample.npu_freq_mhz,
                "processes": processes,
            },
            "power": {
                // Intel RAPL / PDH Energy Meter：package=封装总功耗（与 LHM "CPU Package" 同源）
                "package_w": sample.package_power_w,
                "cores_w": sample.cores_power_w,
                "graphics_w": sample.graphics_power_w,
                "dram_w": sample.dram_power_w,
                // 0.1.0 旧键保留为兼容别名：旧 soc_w 实际应是 package，旧 cpu_w 对应 cores
                "soc_w": sample.package_power_w,
                "cpu_w": sample.cores_power_w,
            },
            "thermal": {
                "temp_c": sample.temp_c,
                "temp_wall_c": self.cfg.temp_wall_c,
            },
            "system": {
                "cpu_pct": sample.cpu_util_pct,
                "gpu_3d_pct": sample.gpu_3d_pct,
                "video_codec_pct": sample.video_codec_pct,
                "on_ac": sample.on_ac,
                "battery_pct": sample.battery_pct,
            },
            "load": {
                "class": load.id(),
                "key": load.key(),
                "name": load.name(),
                "hint": load.hint(),
                "classes": [
                    {"class": 0, "key": "idle", "name": "空闲"},
                    {"class": 1, "key": "office", "name": "轻办公"},
                    {"class": 2, "key": "npu", "name": "NPU 推理"},
                    {"class": 3, "key": "video", "name": "视频编解码"},
                    {"class": 4, "key": "graphics", "name": "游戏 / 图形"},
                    {"class": 5, "key": "compute", "name": "编译 / 渲染"}
                ]
            },
            "mode": self.cfg.mode,
            "level": {
                "current": level,
                "manual": self.cfg.manual_level,
                "min": self.cfg.min_level,
                "max": self.cfg.max_level,
                "perf_floor": self.cfg.perf_floor,
                "heuristic": heuristic,
                "model_suggested": model_suggested,
                "source": source,
            },
            "power_target": {
                "w": self.cfg.power_target_w,
                "enabled": self.cfg.power_target_w > 0.0,
                "exceeded": self.cfg.power_target_w > 0.0
                    && sample.package_power_w.map(|p| p > self.cfg.power_target_w + 0.15).unwrap_or(false),
                "enforcing": self.cfg.power_target_w > 0.0 && self.power_target_cap_active,
                "cpu_cap": if self.cfg.power_target_w > 0.0 && self.power_target_cap_active {
                    power_target_cap_profile(self.cfg.power_target_w)
                } else {
                    None
                },
                "over_w": sample.package_power_w.map(|p| (p - self.cfg.power_target_w).max(0.0)).unwrap_or(0.0),
                "hardware_writable": false,
                "note": "软件策略目标（0.15 W 容差）：超目标先降档，幅度显著时在当前原电源方案启用分级处理器限制档（5 W → 关睿频 + 核心 25% + 最大状态 20%，实测 4 核 CPU 满载约 5.5 W；按最近实测档位选择 3.8 / 5.5 / 10.4 / 24.1 / 24.8 W），回落到目标 75% 以下连续 3 次解除；Intel NPU 驱动只读功率域（canControl=0），Windows 无公开 NPU 硬限幅接口，NPU 满载或平台底噪高于目标时仍可能高于目标。"
            },
            "knobs": {
                "ecoqos": action.ecoqos,
                "cpu_cap": action.cpu_cap.or(action.level_cap),
                "level_cap": action.level_cap,
                "target_cap": action.cpu_cap,
                "cpu_cap_pct": action.cpu_cap.or(action.level_cap).map(|c| c.max_pct),
                "npu_power_limit_writable": false,
                "npu_power_readable": false,
                "npu_freq_readable": false,
                "npu_temp_readable": false,
            },
            "model": model_status,
            "alerts": self.alerts.iter().cloned().collect::<Vec<_>>(),
            "plugins": self.plugins.manifests(),
            "settings": {
                "autostart": self.cfg.autostart,
                "minimize_to_tray": self.cfg.minimize_to_tray,
                "theme": self.cfg.theme,
                "sample_interval_ms": self.cfg.sample_interval_ms,
                "log_samples": self.cfg.log_samples,
                "learning_rate": self.cfg.model_learning_rate,
                "backend": self.cfg.backend,
                "mock_scenario": self.backend.scenario().unwrap_or_else(|| self.cfg.mock_scenario.clone()),
                "temp_wall_c": self.cfg.temp_wall_c,
                "perf_floor": self.cfg.perf_floor,
                "power_target_w": self.cfg.power_target_w,
            },
            "notes": sample.notes,
            "warnings": self.warnings,
            "capabilities": {
                "npu_power_limit_writable": false,
                "note": "Windows 没有公开接口写入 Intel NPU 功耗上限；档位通过对当前电源方案的处理器频率/睿频/核心上限设置与 NPU 活跃进程效率模式落地，不切换基础电源方案，不修改亮度、息屏、睡眠、硬盘、电池、PCIe、按钮等设置。NPU 专属功耗/频率/温度无公开读取接口，面板如实显示 N/A。"
            }
        })
    }

    fn save_cfg(&self) -> Result<()> {
        self.cfg.save(&self.data_dir)
    }

    fn flush_backend_events(&mut self) {
        for ev in self.backend.drain_events() {
            self.logger.append(&json!({
                "ts": now_ms(),
                "event": "backend",
                "message": ev,
            }));
        }
    }

    fn rebuild_backend(&mut self) {
        self.backend.restore();
        self.flush_backend_events();
        self.backend = create_backend(&self.cfg.backend, &self.cfg.mock_scenario, &self.data_dir);
    }

    /// 处理 JSON 命令，返回 {ok, data|error}
    pub fn handle_command(&mut self, payload: &Value) -> Value {
        let cmd = payload.get("cmd").and_then(|v| v.as_str()).unwrap_or("");
        let res: Result<Value> = match cmd {
            "get_state" => Ok(self.snapshot()),
            "set_mode" => {
                let mode = payload.get("mode").and_then(|v| v.as_str()).unwrap_or("");
                if mode != "smart" && mode != "manual" {
                    Err(anyhow!("mode 只能是 smart 或 manual"))
                } else {
                    self.cfg.mode = mode.to_string();
                    self.save_cfg().map(|_| self.snapshot())
                }
            }
            "set_manual_level" => {
                let level = payload.get("level").and_then(|v| v.as_u64()).unwrap_or(0);
                if !(1..=5).contains(&level) {
                    Err(anyhow!("level 必须在 1..5"))
                } else {
                    self.cfg.manual_level = level as u8;
                    // 手动点选档位即视为切到手动模式，避免智能模式在下一周期立刻覆盖用户选择
                    self.cfg.mode = "manual".into();
                    let sample = self.last_sample.clone().unwrap_or_default();
                    if let Some(p) = self.plugins.primary_mut() {
                        p.feedback(&sample, &self.cfg, self.cfg.manual_level);
                    }
                    // 手动设定立即生效一次，不等下一个周期（仍受软件功耗目标约束）
                    let (eff_level, target_exceeded, cpu_cap, target_enforcing) =
                        self.power_target_decision(self.cfg.manual_level, &sample);
                    let action = Action::from_level_with_cpu_cap(eff_level, cpu_cap);
                    let _ = self.backend.apply(&action);
                    self.last_action = Some(action);
                    self.applied_level = eff_level;
                    self.applied_source = if target_exceeded || target_enforcing { "manual+power_target".into() } else { "manual".into() };
                    self.save_cfg().map(|_| self.snapshot())
                }
            }
            "set_bounds" => {
                let min = payload.get("min").and_then(|v| v.as_u64()).unwrap_or(0);
                let max = payload.get("max").and_then(|v| v.as_u64()).unwrap_or(0);
                if !(1..=5).contains(&min) || !(1..=5).contains(&max) {
                    Err(anyhow!("区间必须在 1..5"))
                } else if min > max {
                    Err(anyhow!("最低档位不能高于最高档位"))
                } else {
                    self.cfg.min_level = min as u8;
                    self.cfg.max_level = max as u8;
                    self.save_cfg().map(|_| self.snapshot())
                }
            }
            "set_temp_wall" => {
                let wall = payload.get("temp_wall_c").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                if !(55.0..=100.0).contains(&wall) {
                    Err(anyhow!("温度墙需在 55..100°C"))
                } else {
                    self.cfg.temp_wall_c = wall;
                    self.save_cfg().map(|_| self.snapshot())
                }
            }
            "set_perf_floor" => {
                let p = payload.get("perf_floor").and_then(|v| v.as_u64()).unwrap_or(0);
                if !(1..=5).contains(&p) {
                    Err(anyhow!("性能下限需在 1..5"))
                } else {
                    self.cfg.perf_floor = p as u8;
                    self.save_cfg().map(|_| self.snapshot())
                }
            }
            "set_power_target" => {
                let w = payload.get("power_target_w").and_then(|v| v.as_f64()).unwrap_or(-1.0) as f32;
                if !w.is_finite() || w < 0.0 || w > 45.0 {
                    Err(anyhow!("功耗目标需在 0（关闭）或 0.5..45.0 W"))
                } else if w > 0.0 && w < 0.5 {
                    Err(anyhow!("功耗目标不能低于 0.5 W；关闭请传 0"))
                } else {
                    self.cfg.power_target_w = if w == 0.0 { 0.0 } else { ((w * 10.0).round() / 10.0).clamp(0.5, 45.0) };
                    // 目标值变化后重置迟滞状态：关闭/调高目标立即解除旧限制档，调低目标立即按新档位重算
                    self.power_target_cap_active = false;
                    self.power_target_below_ticks = 0;
                    match self.save_cfg() {
                        Ok(()) => {
                            // 立即按新目标重算一次，确保关闭目标时马上解除处理器上限、设置新目标时马上生效
                            if self.last_sample.is_some() {
                                self.tick();
                            }
                            Ok(self.snapshot())
                        }
                        Err(e) => Err(anyhow!(e.to_string())),
                    }
                }
            }
            "set_settings" => self.cmd_set_settings(payload),
            "set_backend" => {
                let b = payload.get("backend").and_then(|v| v.as_str()).unwrap_or("");
                if b != "real" && b != "mock" {
                    Err(anyhow!("backend 只能是 real 或 mock"))
                } else {
                    self.cfg.backend = b.to_string();
                    self.rebuild_backend();
                    self.save_cfg().map(|_| self.snapshot())
                }
            }
            "set_mock_scenario" => {
                let sc = payload.get("scenario").and_then(|v| v.as_str()).unwrap_or("");
                const ALLOWED: [&str; 9] = [
                    "idle", "office", "light", "heavy", "burst", "thermal", "video", "game", "compile",
                ];
                if !ALLOWED.contains(&sc) {
                    Err(anyhow!("未知模拟场景：{sc}"))
                } else {
                    self.cfg.mock_scenario = sc.to_string();
                    self.backend.set_scenario(sc);
                    self.save_cfg().map(|_| self.snapshot())
                }
            }
            "set_learning_rate" => {
                let lr = payload.get("learning_rate").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                if !(0.001..=0.2).contains(&lr) {
                    Err(anyhow!("学习率需在 0.001..0.2"))
                } else {
                    self.cfg.model_learning_rate = lr;
                    self.save_cfg().map(|_| self.snapshot())
                }
            }
            "reset_model" => {
                if let Some(p) = self.plugins.primary_mut() {
                    p.reset_model();
                }
                self.push_alert("info", "已重置在线模型为离线预训练初始权重", PLUGIN_ID);
                Ok(self.snapshot())
            }
            "clear_alerts" => {
                self.alerts.clear();
                Ok(self.snapshot())
            }
            "get_logs" => {
                let lines = self.logger.tail(200);
                Ok(json!({ "lines": lines, "path": self.logger.log_path().to_string_lossy() }))
            }
            "tick_now" => {
                self.tick();
                Ok(self.snapshot())
            }
            other => {
                if let Some(r) = self.plugins.dispatch_command(other, payload) {
                    r.map_err(|e| anyhow!(e))
                } else {
                    Err(anyhow!("未知命令：{other}"))
                }
            }
        };
        match res {
            Ok(data) => json!({"ok": true, "data": data}),
            Err(e) => json!({"ok": false, "error": e.to_string()}),
        }
    }

    fn cmd_set_settings(&mut self, payload: &Value) -> Result<Value> {
        if let Some(v) = payload.get("minimize_to_tray").and_then(|v| v.as_bool()) {
            self.cfg.minimize_to_tray = v;
        }
        if let Some(v) = payload.get("theme").and_then(|v| v.as_str()) {
            if v != "system" && v != "light" && v != "dark" {
                return Err(anyhow!("theme 只能是 system/light/dark"));
            }
            self.cfg.theme = v.to_string();
        }
        if let Some(v) = payload.get("sample_interval_ms").and_then(|v| v.as_u64()) {
            if !(250..=300_000).contains(&v) {
                return Err(anyhow!("采样周期需在 250..300000 ms（0.5–300 秒）"));
            }
            self.cfg.sample_interval_ms = v;
        }
        if let Some(v) = payload.get("log_samples").and_then(|v| v.as_bool()) {
            self.cfg.log_samples = v;
        }
        if let Some(v) = payload.get("autostart").and_then(|v| v.as_bool()) {
            apply_autostart(v, &self.exe_path)?;
            self.cfg.autostart = v;
        }
        self.cfg.sanitize();
        self.save_cfg()?;
        Ok(self.snapshot())
    }

    pub fn shutdown(&mut self) {
        self.plugins.stop_all();
        self.backend.restore();
        self.flush_backend_events();
        let _ = self.cfg.save(&self.data_dir);
    }
}

// ===================== 全局运行时 =====================

pub struct Runtime {
    pub engine: Arc<Mutex<Engine>>,
    pub stop: Arc<AtomicBool>,
    pub thread: Option<JoinHandle<()>>,
}

static RUNTIME: OnceLock<Mutex<Option<Runtime>>> = OnceLock::new();

fn runtime_slot() -> &'static Mutex<Option<Runtime>> {
    RUNTIME.get_or_init(|| Mutex::new(None))
}

/// 初始化引擎并启动后台采样线程，返回快照 JSON 字符串
pub fn init(data_dir: &str, exe_path: &str) -> String {
    let mut slot = runtime_slot().lock().unwrap();
    if slot.is_some() {
        drop(slot);
        return snapshot_json();
    }
    let dir = PathBuf::from(data_dir);
    let engine = Arc::new(Mutex::new(Engine::new(dir, exe_path.to_string(), None)));
    let stop = Arc::new(AtomicBool::new(false));
    let eng_thread = engine.clone();
    let stop_thread = stop.clone();
    let handle = thread::Builder::new()
        .name("nputune-tick".into())
        .spawn(move || loop {
            if stop_thread.load(Ordering::Relaxed) {
                break;
            }
            let interval = {
                let g = eng_thread.lock().unwrap();
                g.cfg.sample_interval_ms
            };
            let mut slept = 0u64;
            while slept < interval && !stop_thread.load(Ordering::Relaxed) {
                let step = 100u64.min(interval - slept);
                thread::sleep(Duration::from_millis(step));
                slept += step;
            }
            if stop_thread.load(Ordering::Relaxed) {
                break;
            }
            let mut g = eng_thread.lock().unwrap();
            g.tick();
        })
        .expect("spawn tick thread");
    *slot = Some(Runtime { engine, stop, thread: Some(handle) });
    drop(slot);
    // 立即采样一次，让前端首帧就有数据
    snapshot_json_after_tick()
}

fn snapshot_json_after_tick() -> String {
    if let Some(rt) = runtime_slot().lock().unwrap().as_mut() {
        let mut g = rt.engine.lock().unwrap();
        if g.tick_count == 0 {
            g.tick();
        }
        let v = g.snapshot();
        return v.to_string();
    }
    r#"{"error":"runtime not initialized"}"#.to_string()
}

pub fn snapshot_json() -> String {
    match runtime_slot().lock().unwrap().as_ref() {
        Some(rt) => {
            let g = rt.engine.lock().unwrap();
            g.snapshot().to_string()
        }
        None => r#"{"error":"runtime not initialized"}"#.to_string(),
    }
}

pub fn command_json(cmd: &str) -> String {
    let payload: Value = match serde_json::from_str(cmd) {
        Ok(v) => v,
        Err(e) => return json!({"ok": false, "error": format!("命令不是合法 JSON: {e}")}).to_string(),
    };
    match runtime_slot().lock().unwrap().as_ref() {
        Some(rt) => {
            let mut g = rt.engine.lock().unwrap();
            g.handle_command(&payload).to_string()
        }
        None => json!({"ok": false, "error": "runtime not initialized"}).to_string(),
    }
}

/// 单测用：不启动线程，直接构造并 tick 的便捷入口
pub fn engine_for_test(data_dir: &Path, cfg: Config) -> Engine {
    Engine::new(data_dir.to_path_buf(), String::new(), Some(cfg))
}

pub fn shutdown() -> String {
    let taken = runtime_slot().lock().unwrap().take();
    if let Some(mut rt) = taken {
        rt.stop.store(true, Ordering::Relaxed);
        if let Some(h) = rt.thread.take() {
            let _ = h.join();
        }
        let mut g = rt.engine.lock().unwrap();
        g.shutdown();
        json!({"ok": true, "data": "shutdown"}).to_string()
    } else {
        json!({"ok": true, "data": "not running"}).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    fn mock_cfg() -> Config {
        let mut c = Config::default();
        c.backend = "mock".into();
        c.mock_scenario = "light".into();
        c.sample_interval_ms = 1000;
        c
    }

    #[test]
    fn mock_engine_end_to_end() {
        let dir = std::env::temp_dir().join(format!("nputune_engine_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut eng = engine_for_test(&dir, mock_cfg());
        for _ in 0..15 {
            eng.tick();
        }
        let snap = eng.snapshot();
        assert_eq!(snap["backend"], "mock");
        assert!(snap["npu"]["util_pct"].as_f64().unwrap() > 0.0);
        assert!(snap["power"]["soc_w"].as_f64().unwrap() > 0.0);
        // 新口径：package_w 为 CPU 封装总功耗（应最大），cores/graphics/dram 均齐备
        let pkg = snap["power"]["package_w"].as_f64().unwrap();
        let cores = snap["power"]["cores_w"].as_f64().unwrap();
        let graphics = snap["power"]["graphics_w"].as_f64().unwrap();
        let dram = snap["power"]["dram_w"].as_f64().unwrap();
        assert!(pkg > cores && cores > dram && graphics > 0.0, "pkg={pkg} cores={cores} gfx={graphics} dram={dram}");
        assert_eq!(snap["power"]["soc_w"], snap["power"]["package_w"], "旧 soc_w 键应为 package_w 的兼容别名");
        assert_eq!(snap["power"]["cpu_w"], snap["power"]["cores_w"], "旧 cpu_w 键应为 cores_w 的兼容别名");
        assert_eq!(eng.tick_count, 15);
        // 智能模式档位必须在用户区间内
        let lvl = snap["level"]["current"].as_u64().unwrap();
        assert!((1..=5).contains(&lvl));
        // 手动模式立即生效
        let r = eng.handle_command(&json!({"cmd":"set_mode","mode":"manual"}));
        assert_eq!(r["ok"], true);
        let r = eng.handle_command(&json!({"cmd":"set_manual_level","level":5}));
        assert_eq!(r["ok"], true);
        assert_eq!(r["data"]["level"]["current"], 5);
        assert!(r["data"]["knobs"]["cpu_cap"].is_null(), "5 档满血不施加处理器限制档");
        assert!(r["data"]["knobs"]["level_cap"].is_null(), "5 档 level_cap 应为空");
        // 越界参数必须拒绝
        let r = eng.handle_command(&json!({"cmd":"set_bounds","min":4,"max":2}));
        assert_eq!(r["ok"], false);
        let r = eng.handle_command(&json!({"cmd":"set_manual_level","level":9}));
        assert_eq!(r["ok"], false);
        let r = eng.handle_command(&json!({"cmd":"nonsense"}));
        assert_eq!(r["ok"], false);
        // 日志落盘
        assert!(dir.join("logs").join("nputune.jsonl").exists());
        assert!(dir.join("config.json").exists());
        eng.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn smart_mode_stays_within_bounds_and_handles_thermal() {
        let dir = std::env::temp_dir().join(format!("nputune_engine_test2_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut cfg = mock_cfg();
        cfg.min_level = 2;
        cfg.max_level = 4;
        cfg.temp_wall_c = 80.0;
        let mut eng = engine_for_test(&dir, cfg);
        let _ = eng.handle_command(&json!({"cmd":"set_mock_scenario","scenario":"thermal"}));
        for _ in 0..20 {
            eng.tick();
            let snap = eng.snapshot();
            let lvl = snap["level"]["current"].as_u64().unwrap();
            assert!((2..=4).contains(&lvl), "lvl={lvl} out of bounds");
        }
        let snap = eng.snapshot();
        let temp = snap["thermal"]["temp_c"].as_f64().unwrap();
        assert!(temp > 80.0);
        // 超过温度墙 5°C 必须压到用户区间最低档 2
        assert_eq!(snap["level"]["current"], 2);
        assert_eq!(snap["level"]["source"], "thermal-guard");
        eng.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn alerts_are_reported_when_model_missing_in_test_env() {
        // 单测环境下若未提供 onnxruntime.dll，插件应自动回退且给出告警
        let dir = std::env::temp_dir().join(format!("nputune_engine_test3_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // 注意：不要在此修改全局 NPUTUNE_ORT_DLL，否则会与并行运行的模型测试竞争；
        // 这里只断言“模型可用”或“回退规则引擎并告警”二者之一的稳定不变量。
        let mut cfg = mock_cfg();
        cfg.backend = "mock".into();
        let mut eng = engine_for_test(&dir, cfg);
        eng.tick();
        let snap = eng.snapshot();
        let model_ready = snap["model"]["ready"].as_bool().unwrap_or(false);
        if !model_ready {
            assert_eq!(snap["level"]["source"], "heuristic-no-model");
            let alerts = snap["alerts"].as_array().unwrap();
            assert!(!alerts.is_empty());
        }
        eng.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn numeric_power_target_lowers_level_and_respects_tolerance() {
        // 关闭目标时不改档
        assert_eq!(apply_power_target(4, 0.0, Some(20.0)), (4, false));
        // 未超过目标 + 0.15 W 容差，不触发
        assert_eq!(apply_power_target(4, 5.0, Some(5.10)), (4, false));
        // 轻度超目标降 1 档
        assert_eq!(apply_power_target(4, 5.0, Some(5.8)), (3, true));
        // 超出目标 1.5 W 以上直接压到 1 档
        assert_eq!(apply_power_target(4, 5.0, Some(7.2)), (1, true));
        // 已是 1 档则保持 1 档但仍标记超限
        assert_eq!(apply_power_target(1, 5.0, Some(17.0)), (1, true));
        // 没有功耗读数时不动
        assert_eq!(apply_power_target(3, 5.0, None), (3, false));
        // 配置夹紧：0 保持关闭，0.1→0.5，99→45，0.1 W 步进
        let mut c = Config::default();
        c.power_target_w = 5.04;
        c.sanitize();
        assert_eq!(c.power_target_w, 5.0);
        c.power_target_w = 0.1;
        c.sanitize();
        assert_eq!(c.power_target_w, 0.5);
        c.power_target_w = 99.0;
        c.sanitize();
        assert_eq!(c.power_target_w, 45.0);
        c.power_target_w = 0.0;
        c.sanitize();
        assert_eq!(c.power_target_w, 0.0);
    }

    #[test]
    fn power_target_command_validates_persists_and_logs() {
        let dir = std::env::temp_dir().join(format!("nputune_engine_test_target_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut eng = engine_for_test(&dir, mock_cfg());
        assert_eq!(eng.handle_command(&json!({"cmd":"set_mode","mode":"manual"}))["ok"], true);
        assert_eq!(eng.handle_command(&json!({"cmd":"set_manual_level","level":5}))["ok"], true);

        // 5.0 W 接受并持久化，快照明确标注不可写硬件
        let r = eng.handle_command(&json!({"cmd":"set_power_target","power_target_w":5.0}));
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(r["data"]["power_target"]["w"], 5.0);
        assert_eq!(r["data"]["power_target"]["enabled"], true);
        assert_eq!(r["data"]["power_target"]["hardware_writable"], false);
        assert_eq!(r["data"]["settings"]["power_target_w"], 5.0);

        // 非法值必须拒绝
        assert_eq!(eng.handle_command(&json!({"cmd":"set_power_target","power_target_w":0.1}))["ok"], false);
        assert_eq!(eng.handle_command(&json!({"cmd":"set_power_target","power_target_w":45.1}))["ok"], false);

        // 0.5 W 低于 mock 封装功耗：tick 必须降档并告警、日志落字段
        assert_eq!(eng.handle_command(&json!({"cmd":"set_power_target","power_target_w":0.5}))["ok"], true);
        eng.tick();
        let snap = eng.snapshot();
        assert_eq!(snap["power_target"]["enabled"], true);
        assert_eq!(snap["power_target"]["exceeded"], true);
        assert!(snap["power_target"]["over_w"].as_f64().unwrap() > 0.0);
        let lvl = snap["level"]["current"].as_u64().unwrap();
        assert!(lvl <= 4, "超目标后应降档，实际 {lvl}");
        assert!(snap["level"]["source"].as_str().unwrap().contains("+power_target"));
        let alerts = snap["alerts"].as_array().unwrap();
        assert!(alerts.iter().any(|a| a["message"].as_str().unwrap_or("").contains("超过目标")));
        let target_alerts = |s: &Value| s["alerts"].as_array().unwrap().iter().filter(|a| a["source"] == "power_target").count();
        assert_eq!(target_alerts(&snap), 1);
        // 继续 tick（读数随档位/时间变化）时，冷却期内不得重复新增 power_target 告警
        eng.tick();
        let snap2 = eng.snapshot();
        assert!(snap2["power_target"]["exceeded"].as_bool().unwrap());
        assert_eq!(target_alerts(&snap2), 1, "同一超限告警 30 秒内不应随读数变化重复入库");

        let cfg: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("config.json")).unwrap()).unwrap();
        assert_eq!(cfg["power_target_w"], 0.5);
        let log_text = std::fs::read_to_string(dir.join("logs").join("nputune.jsonl")).unwrap();
        let last: Value = serde_json::from_str(log_text.lines().last().unwrap()).unwrap();
        assert_eq!(last["power_target_w"], 0.5);
        assert_eq!(last["power_target_exceeded"], true);
        assert_eq!(last["power_target_enforcing"], true);
        assert_eq!(last["cpu_cap_max_pct"], 15);
        assert_eq!(last["cpu_cap_cores_pct"], 15);
        assert_eq!(last["cpu_cap_boost_mode"], 0);

        // 0 关闭：后续 tick 不再带目标来源
        let r = eng.handle_command(&json!({"cmd":"set_power_target","power_target_w":0.0}));
        assert_eq!(r["ok"], true);
        let snap = r["data"].clone();
        assert_eq!(snap["power_target"]["enabled"], false);
        assert_eq!(snap["power_target"]["enforcing"], false);
        assert!(snap["power_target"]["cpu_cap"].is_null());
        assert!(snap["knobs"].get("cpu_cap").map(|v| v.is_null()).unwrap_or(false));
        assert!(!snap["power_target"]["exceeded"].as_bool().unwrap());
        eng.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn power_target_cpu_cap_triggers_hysteresis_and_releases() {
        // 触发条件：超过目标 +0.15 容差且超出量超过 max(0.5 W, 目标 5%)
        assert!(!power_target_cap_trigger(5.0, 5.10));
        assert!(!power_target_cap_trigger(5.0, 5.30));
        assert!(power_target_cap_trigger(5.0, 5.60));
        assert!(!power_target_cap_trigger(45.0, 45.50));
        assert!(power_target_cap_trigger(45.0, 47.50));
        assert!(!power_target_cap_trigger(0.0, 20.0));
        assert!((power_target_cap_release_threshold(5.0) - 3.75).abs() < 0.001);

        let dir = std::env::temp_dir().join(format!("nputune_engine_test_cpu_cap_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut cfg = mock_cfg();
        cfg.mode = "manual".into();
        cfg.manual_level = 5;
        cfg.power_target_w = 5.0;
        let mut eng = engine_for_test(&dir, cfg);
        eng.tick();
        let snap = eng.snapshot();
        assert_eq!(snap["power_target"]["enforcing"], true);
        // 5 W 目标：关睿频 + 核心 25%（约 2 核）+ 最大状态 20%，实测满载约 5.5 W
        assert_eq!(snap["power_target"]["cpu_cap"]["max_pct"], 20);
        assert_eq!(snap["power_target"]["cpu_cap"]["cores_pct"], 25);
        assert_eq!(snap["power_target"]["cpu_cap"]["boost_mode"], 0);
        assert_eq!(snap["knobs"]["cpu_cap"]["max_pct"], 20);
        assert_eq!(snap["knobs"]["cpu_cap"]["cores_pct"], 25);
        assert_eq!(snap["knobs"]["cpu_cap"]["boost_mode"], 0);
        assert_eq!(snap["level"]["current"], 1);
        assert!(snap["level"]["source"].as_str().unwrap().contains("+power_target"));
        let alerts = snap["alerts"].as_array().unwrap();
        assert!(alerts.iter().any(|a| {
            let m = a["message"].as_str().unwrap_or("");
            m.contains("处理器限制档") && m.contains("核心上限 25%") && m.contains("睿频关闭")
        }));

        // 关闭目标立即重算并解除限制档（无需等待下一个采样周期）
        let r = eng.handle_command(&json!({"cmd":"set_power_target","power_target_w":0.0}));
        assert_eq!(r["ok"], true);
        assert_eq!(r["data"]["power_target"]["enforcing"], false);
        assert!(r["data"]["power_target"]["cpu_cap"].is_null());
        assert!(r["data"]["knobs"]["cpu_cap"].is_null());
        assert!(!r["data"]["level"]["source"].as_str().unwrap().contains("+power_target"));
        eng.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cpu_cap_profile_ladder_picks_nearest_measured_tier() {
        let p05 = power_target_cap_profile(0.5).unwrap();
        assert_eq!((p05.max_pct, p05.cores_pct, p05.boost_mode), (15, 15, 0));
        assert!((p05.expected_full_load_w() - 3.8).abs() < 0.01);

        let p5 = power_target_cap_profile(5.0).unwrap();
        assert_eq!((p5.max_pct, p5.cores_pct, p5.boost_mode), (20, 25, 0));
        assert!((p5.expected_full_load_w() - 5.5).abs() < 0.01);
        assert!(p5.label().contains("核心上限 25%") && p5.label().contains("睿频关闭"));

        let p10 = power_target_cap_profile(10.0).unwrap();
        assert_eq!((p10.max_pct, p10.cores_pct, p10.boost_mode), (100, 100, 0));
        assert!((p10.expected_full_load_w() - 10.4).abs() < 0.01);

        let p20 = power_target_cap_profile(20.0).unwrap();
        assert_eq!((p20.max_pct, p20.cores_pct, p20.boost_mode), (60, 100, 1));
        assert!((p20.expected_full_load_w() - 24.1).abs() < 0.01);

        let p30 = power_target_cap_profile(30.0).unwrap();
        assert_eq!((p30.max_pct, p30.cores_pct, p30.boost_mode), (80, 100, 1));
        assert!((p30.expected_full_load_w() - 24.8).abs() < 0.01);

        assert!(power_target_cap_profile(0.0).is_none());
        assert!(power_target_cap_profile(-1.0).is_none());
    }

    #[test]
    fn sample_interval_setting_accepts_full_ui_range() {
        let dir = std::env::temp_dir().join(format!("nputune_engine_test_interval_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut eng = engine_for_test(&dir, mock_cfg());
        let r = eng.handle_command(&json!({"cmd":"set_settings","sample_interval_ms":300000}));
        assert_eq!(r["ok"], true, "300 秒自定义采样应被接受: {r}");
        assert_eq!(r["data"]["settings"]["sample_interval_ms"], 300000);
        assert_eq!(eng.handle_command(&json!({"cmd":"set_settings","sample_interval_ms":500}))["ok"], true);
        assert_eq!(eng.handle_command(&json!({"cmd":"set_settings","sample_interval_ms":300001}))["ok"], false);
        assert_eq!(eng.handle_command(&json!({"cmd":"set_settings","sample_interval_ms":249}))["ok"], false);
        eng.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn power_target_alert_cooldown_ignores_varying_readings() {
        let dir = std::env::temp_dir().join(format!("nputune_engine_test_alert_cooldown_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut eng = engine_for_test(&dir, mock_cfg());
        let msg_a = "封装功耗 17.23 W 超过目标 5.00 W，已降至 1 档；Windows 不支持写入 NPU 硬功耗上限";
        let msg_b = "封装功耗 18.86 W 超过目标 5.00 W，已降至 1 档；Windows 不支持写入 NPU 硬功耗上限";
        eng.push_alert("warn", msg_a, "power_target");
        eng.push_alert("warn", msg_b, "power_target");
        let hits = eng.alerts.iter().filter(|a| a.source == "power_target").count();
        assert_eq!(hits, 1, "同一目标超限告警在 30 秒冷却内不应因读数变化重复入库: {:?}", eng.alerts);
        // 不同来源/不同类别的告警不应被错误合并
        eng.push_alert("error", msg_b, "backend");
        assert_eq!(eng.alerts.len(), 2);
        eng.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }
}

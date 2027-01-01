//! 插件框架：统一清单（manifest）、生命周期（tick/feedback/stop）与命令路由。
//! 当前内置第一个插件 `npu.power`（NPU 功耗面板），后续插件只需实现 Plugin trait 并注册进 PluginManager。

use crate::backend::{now_ms, Sample};
use crate::config::Config;
use crate::controller::{
    build_features, feature_raw_values, heuristic_level, temp_or_default, HeuristicState, LoadClass,
};
use crate::model::{DecisionRecord, ModelStatus, PolicyModel};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub capabilities: Vec<String>,
    pub knobs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Alert {
    pub ts_ms: u64,
    pub severity: String,
    pub source: String,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct PluginDecision {
    pub level: u8,
    pub source: String,
    pub heuristic_level: u8,
    pub model_suggested: Option<u8>,
    pub model_status: Option<ModelStatus>,
    pub alerts: Vec<Alert>,
}

pub trait Plugin: Send {
    fn manifest(&self) -> PluginManifest;
    /// 每个采样周期调用一次：给出目标档位（smart 模式生效）
    fn tick(&mut self, sample: &Sample, cfg: &Config, smart: bool) -> PluginDecision;
    /// 用户手动档位反馈
    fn feedback(&mut self, sample: &Sample, cfg: &Config, manual_level: u8);
    /// 重置在线模型
    fn reset_model(&mut self);
    /// 退出前持久化
    fn stop(&mut self);
    /// 插件自定义命令
    fn command(&mut self, _cmd: &str, _payload: &Value) -> Option<Result<Value, String>> {
        None
    }
}

pub struct PluginManager {
    plugins: Vec<Box<dyn Plugin>>,
}

impl PluginManager {
    pub fn new() -> Self {
        Self { plugins: Vec::new() }
    }

    pub fn register(&mut self, plugin: Box<dyn Plugin>) {
        self.plugins.push(plugin);
    }

    pub fn manifests(&self) -> Vec<PluginManifest> {
        self.plugins.iter().map(|p| p.manifest()).collect()
    }

    pub fn primary_mut(&mut self) -> Option<&mut Box<dyn Plugin>> {
        self.plugins.first_mut()
    }

    pub fn stop_all(&mut self) {
        for p in self.plugins.iter_mut() {
            p.stop();
        }
    }

    pub fn dispatch_command(&mut self, cmd: &str, payload: &Value) -> Option<Result<Value, String>> {
        for p in self.plugins.iter_mut() {
            if let Some(r) = p.command(cmd, payload) {
                return Some(r);
            }
        }
        None
    }
}

// ===================== npu.power 插件 =====================

pub const PLUGIN_ID: &str = "npu.power";
const WARMUP_TICKS: u64 = 8;

/// 告警冷却键：去掉消息里的数字/符号，避免“封装功耗 17.2 W…/18.5 W…”或“温度 85.0°C/86.0°C”
/// 因每次读数不同而生成新键，导致 30/60 秒冷却形同虚设、每个采样周期都重复刷同一条告警。
pub fn alert_cooldown_key(message: &str) -> String {
    message
        .chars()
        .filter(|c| !c.is_ascii_digit() && !matches!(c, '.' | '-' | '+'))
        .take(24)
        .collect()
}

pub struct NpuPowerPlugin {
    model: Option<PolicyModel>,
    model_error: Option<String>,
    heuristic: HeuristicState,
    alerts: VecDeque<Alert>,
    alert_cooldown: HashMap<String, u64>,
    last_decision: Option<(u64, u8, String, u8, Option<u8>)>,
}

impl NpuPowerPlugin {
    pub fn new(data_dir: &Path, ort_dll: &Path) -> Self {
        let (model, model_error) = match PolicyModel::new(data_dir, ort_dll) {
            Ok(m) => (Some(m), None),
            Err(e) => (None, Some(e.to_string())),
        };
        let mut plugin = Self {
            model,
            model_error,
            heuristic: HeuristicState::default(),
            alerts: VecDeque::new(),
            alert_cooldown: HashMap::new(),
            last_decision: None,
        };
        if let Some(err) = plugin.model_error.clone() {
            plugin.push_alert_internal(
                now_ms(),
                "warn",
                &format!("ONNX 小模型不可用，已自动回退纯规则策略：{err}"),
                true,
            );
        }
        plugin
    }

    fn push_alert_internal(&mut self, ts_ms: u64, severity: &str, message: &str, force: bool) {
        let key: String = alert_cooldown_key(message);
        if !force {
            if let Some(last) = self.alert_cooldown.get(&key) {
                if ts_ms.saturating_sub(*last) < 60_000 {
                    return;
                }
            }
        }
        self.alert_cooldown.insert(key, ts_ms);
        self.alerts.push_back(Alert {
            ts_ms,
            severity: severity.into(),
            source: PLUGIN_ID.into(),
            message: message.into(),
        });
        while self.alerts.len() > 30 {
            self.alerts.pop_front();
        }
    }

    pub fn last_decision(&self) -> Option<(u64, u8, String, u8, Option<u8>)> {
        self.last_decision.clone()
    }
}

impl Plugin for NpuPowerPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: PLUGIN_ID.into(),
            name: "NPU 功耗面板".into(),
            version: crate::APP_VERSION.into(),
            description: "实时展示 NPU 利用率、CPU Package 封装功耗（RAPL PKG）、GPU/视频引擎负载与温度，并用 ONNX 小型 GRU 策略模型结合 6 类负载识别智能选择功耗档位；通过当前电源方案的处理器频率/核心上限/睿频限制与 NPU 活跃进程效率模式落地，只控处理器，不切换电源方案、不改亮度/息屏/睡眠等设置。".into(),
            capabilities: vec![
                "telemetry:npu_util".into(),
                "telemetry:package_power".into(),
                "telemetry:temperature".into(),
                "telemetry:gpu_video_engine".into(),
                "control:processor_cap".into(),
                "control:process_ecoqos".into(),
                "control:software_power_target".into(),
                "policy:heuristic".into(),
                "policy:load_classifier".into(),
                "policy:onnx_gru_online".into(),
                "policy:explainable".into(),
            ],
            knobs: vec![
                "处理器限制档（当前电源方案的最小/最大处理器状态、最少/最多核心数、睿频模式；不切换方案、不改其它电源设置）".into(),
                "NPU 活跃进程效率模式（EcoQoS）".into(),
                "软件功耗目标（0.5–45.0 W，0.1 W 步进；超限显著时按目标启用分级处理器限制档，5 W → 关睿频 + 最大 20% + 核心上限 25%）".into(),
            ],
        }
    }

    fn tick(&mut self, sample: &Sample, cfg: &Config, smart: bool) -> PluginDecision {
        let ts = if sample.ts_ms > 0 { sample.ts_ms } else { now_ms() };
        let load = LoadClass::from_sample(sample);
        let heuristic = heuristic_level(sample, cfg, &mut self.heuristic);
        let mut new_alerts: Vec<Alert> = Vec::new();
        let mut pending_alerts: Vec<(String, String, bool)> = Vec::new();

        let mut level = heuristic;
        let mut source: String;
        let mut model_suggested: Option<u8> = None;
        let mut model_status: Option<ModelStatus> = None;

        if let Some(model) = self.model.as_mut() {
            let features = build_features(sample, cfg);
            let raw = feature_raw_values(sample, cfg);
            match model.infer(&features, &raw) {
                Ok(out) => {
                    let clamped = out.suggested_level.clamp(cfg.min_level, cfg.max_level);
                    model_suggested = Some(clamped);
                    let warmup = model.updates < WARMUP_TICKS;
                    if warmup {
                        level = heuristic;
                        source = "heuristic-warmup".into();
                    } else {
                        level = clamped;
                        source = "model".into();
                    }

                    // 安全硬限：输出必须在用户设定区间内
                    level = level.clamp(cfg.min_level, cfg.max_level);

                    // 温度硬保护：超过温度墙 5°C 直接压到最低档
                    let temp = temp_or_default(sample);
                    if temp >= cfg.temp_wall_c + 5.0 && level > cfg.min_level {
                        level = cfg.min_level;
                        source = "thermal-guard".into();
                        pending_alerts.push((
                            "warn".into(),
                            format!(
                                "温度 {:.1}°C 超过温度墙 {:.0}°C 达 5°C 以上，已强制降至最低档",
                                temp, cfg.temp_wall_c
                            ),
                            false,
                        ));
                    }

                    let mut reason = if warmup {
                        format!(
                            "模型预热中（{} 次更新 / 需 {} 次），暂用规则目标：{}",
                            model.updates, WARMUP_TICKS, out.reason
                        )
                    } else if clamped != out.suggested_level {
                        format!(
                            "{}；模型建议 {} 档超出区间 {}–{}，夹紧为 {} 档",
                            out.reason, out.suggested_level, cfg.min_level, cfg.max_level, clamped
                        )
                    } else {
                        out.reason.clone()
                    };
                    if source == "thermal-guard" {
                        reason = format!(
                            "热保护优先：热区 {:.1}°C ≥ 温度墙 {:.0}°C + 5°C，强制压到区间最低 {} 档（原 {}）",
                            temp, cfg.temp_wall_c, cfg.min_level, out.reason
                        );
                    }
                    reason.push_str(&format!("；负载识别：{}（{}）", load.name(), load.hint()));
                    model.set_last_reason(reason.clone());
                    model.push_history(DecisionRecord {
                        ts_ms: ts,
                        level,
                        source: source.clone(),
                        heuristic,
                        model_suggested,
                        probs: out.probs.iter().map(|v| (v * 1000.0).round() / 1000.0).collect(),
                        reason,
                        load_name: load.name().to_string(),
                        manual: !smart,
                    });

                    // 在线微调：自动决策只作为弱教师反馈；用户手动纠正由 feedback() 以强标签学习
                    model.auto_update(&features, heuristic, cfg.model_learning_rate);
                    model_status = Some(model.status(true, WARMUP_TICKS, None));
                }
                Err(e) => {
                    // 推理异常：回退规则策略并告警
                    pending_alerts.push((
                        "error".into(),
                        format!("模型推理异常，已回退规则策略：{e}"),
                        false,
                    ));
                    model.reset_state_public();
                    level = heuristic;
                    source = "fallback".into();
                    model_status = Some(model.status(true, WARMUP_TICKS, Some(e.to_string())));
                }
            }
        } else {
            source = "heuristic-no-model".into();
            if let Some(m) = self.model_error.clone() {
                model_status = Some(ModelStatus {
                    ready: false,
                    version: "gru-h16-v2".into(),
                    backbone: "ONNX GRU(16) + Rust 线性输出层在线微调".into(),
                    device: "未加载（模型初始化失败，已回退规则引擎）".into(),
                    warmup: false,
                    samples: 0,
                    updates: 0,
                    manual_samples: 0,
                    auto_samples: 0,
                    updates_manual: 0,
                    updates_auto: 0,
                    replay_size: 0,
                    loss_ema: 0.0,
                    loss_start: 0.0,
                    loss_delta: 0.0,
                    last_loss: 0.0,
                    infer_us: 0.0,
                    last_infer_us: 0,
                    infer_count: 0,
                    last_probs: vec![],
                    param_drift: 0.0,
                    reset_count: 0,
                    manual_boost_ticks: 0,
                    last_reason: String::new(),
                    last_contributions: vec![],
                    history: vec![],
                    error: Some(m),
                });
            }
        }

        for (sev, msg, force) in pending_alerts {
            self.push_alert_internal(ts, &sev, &msg, force);
        }

        // 手动模式下不应用智能决策，但仍保留最近一次决策用于展示
        let _ = smart;
        self.last_decision = Some((ts, level, source.clone(), heuristic, model_suggested));
        new_alerts.extend(self.alerts.drain(..));
        PluginDecision { level, source, heuristic_level: heuristic, model_suggested, model_status, alerts: new_alerts }
    }

    fn feedback(&mut self, sample: &Sample, cfg: &Config, manual_level: u8) {
        let load = LoadClass::from_sample(sample);
        let heuristic_prev = self.last_decision.as_ref().map(|d| d.3).unwrap_or(manual_level);
        if let Some(model) = self.model.as_mut() {
            let features = build_features(sample, cfg);
            model.manual_feedback(&features, manual_level, cfg.model_learning_rate);
            let st = model.status(true, WARMUP_TICKS, None);
            let reason = format!(
                "用户手动选择 {} 档：已作为强标签立即微调输出层（后续 {} 个周期定向学习）",
                crate::model::level_name(manual_level),
                st.manual_boost_ticks
            );
            model.set_last_reason(reason.clone());
            model.push_history(DecisionRecord {
                ts_ms: now_ms(),
                level: manual_level,
                source: "manual".into(),
                heuristic: heuristic_prev,
                model_suggested: None,
                probs: st.last_probs.iter().map(|v| (v * 1000.0).round() / 1000.0).collect(),
                reason,
                load_name: load.name().to_string(),
                manual: true,
            });
        }
    }

    fn reset_model(&mut self) {
        if let Some(model) = self.model.as_mut() {
            model.reset();
        }
    }

    fn stop(&mut self) {
        if let Some(model) = self.model.as_mut() {
            model.save();
        }
    }

    fn command(&mut self, cmd: &str, _payload: &Value) -> Option<Result<Value, String>> {
        match cmd {
            "get_model_status" => {
                let st = self.model.as_ref().map(|m| m.status(true, WARMUP_TICKS, None));
                Some(Ok(json!(st)))
            }
            "get_last_decision" => Some(Ok(match self.last_decision() {
                Some((ts, level, source, heuristic, suggested)) => json!({
                    "ts_ms": ts, "level": level, "source": source,
                    "heuristic_level": heuristic, "model_suggested": suggested
                }),
                None => Value::Null,
            })),
            "get_alerts" => Some(Ok(json!(self.alerts.iter().cloned().collect::<Vec<_>>()))),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alert_cooldown_key_normalizes_varying_numbers() {
        let a = alert_cooldown_key("封装功耗 17.23 W 超过目标 5.00 W，已降至 1 档；Windows 不支持写入 NPU 硬功耗上限");
        let b = alert_cooldown_key("封装功耗 18.86 W 超过目标 5.00 W，已降至 1 档；Windows 不支持写入 NPU 硬功耗上限");
        assert_eq!(a, b, "读数/档位数字变化不应产生新的冷却键");
        let c = alert_cooldown_key("策略模型推理失败：bad input");
        assert_ne!(a, c);
    }

    #[test]
    fn manifest_declares_software_power_target_and_processor_cap() {
        let dir = std::env::temp_dir();
        let plugin = NpuPowerPlugin::new(&dir, dir.join("missing-ort.dll").as_path());
        let m = plugin.manifest();
        assert!(m.capabilities.iter().any(|c| c == "control:software_power_target"));
        assert!(m.capabilities.iter().any(|c| c == "control:processor_cap"));
        assert!(!m.capabilities.iter().any(|c| c == "control:power_overlay"), "不再声明叠加层控制");
        assert!(m.knobs.iter().any(|k| k.contains("软件功耗目标") && k.contains("0.5–45.0 W")));
    }
}

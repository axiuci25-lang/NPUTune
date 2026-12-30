//! 插件框架：统一清单（manifest）、生命周期（tick/feedback/stop）与命令路由。
//! 当前内置第一个插件 `npu.power`（NPU 功耗面板），后续插件只需实现 Plugin trait 并注册进 PluginManager。

use crate::backend::Sample;
use crate::config::Config;
use crate::controller::{build_features, heuristic_level, temp_or_default, HeuristicState};
use crate::model::{ModelStatus, PolicyModel};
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
            plugin.push_alert_internal(crate::backend::now_ms(), "warn", &format!("ONNX 小模型不可用，已自动回退纯规则策略：{err}"), true);
        }
        plugin
    }

    fn push_alert_internal(&mut self, ts_ms: u64, severity: &str, message: &str, force: bool) {
        let key: String = message.chars().take(24).collect();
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
            description: "实时展示 NPU 利用率、CPU Package 封装功耗（RAPL PKG）与温度，并用 ONNX 小型 LSTM 策略模型智能选择功耗档位；档位通过 Windows 电源模式与 NPU 活跃进程效率模式落地。".into(),
            capabilities: vec![
                "telemetry:npu_util".into(),
                "telemetry:package_power".into(),
                "telemetry:temperature".into(),
                "control:power_overlay".into(),
                "control:process_ecoqos".into(),
                "policy:heuristic".into(),
                "policy:onnx_lstm_online".into(),
            ],
            knobs: vec![
                "Windows 电源模式叠加层（节能 / 平衡 / 性能）".into(),
                "NPU 活跃进程效率模式（EcoQoS）".into(),
            ],
        }
    }

    fn tick(&mut self, sample: &Sample, cfg: &Config, smart: bool) -> PluginDecision {
        let ts = if sample.ts_ms > 0 { sample.ts_ms } else { crate::backend::now_ms() };
        let heuristic = heuristic_level(sample, cfg, &mut self.heuristic);
        let mut new_alerts: Vec<Alert> = Vec::new();
        let mut pending_alerts: Vec<(String, String, bool)> = Vec::new();

        let mut level = heuristic;
        let mut source: String;
        let mut model_suggested: Option<u8> = None;
        let mut model_status: Option<ModelStatus> = None;

        if let Some(model) = self.model.as_mut() {
            let features = build_features(sample, cfg);
            match model.infer(&features) {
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
                            format!("温度 {:.1}°C 超过温度墙 {:.0}°C 达 5°C 以上，已强制降至最低档", temp, cfg.temp_wall_c),
                            false,
                        ));
                    }

                    // 在线微调：用启发式目标作为教师信号；手动模式下也持续学习
                    model.online_update(&features, heuristic, cfg.model_learning_rate);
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
                    version: "lstm-h16-v1".into(),
                    backbone: "ONNX LSTM(16) + Rust 线性输出层在线微调".into(),
                    warmup: false,
                    samples: 0,
                    updates: 0,
                    replay_size: 0,
                    loss_ema: 0.0,
                    infer_us: 0.0,
                    last_probs: vec![],
                    last_loss: 0.0,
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
        if let Some(model) = self.model.as_mut() {
            let features = build_features(sample, cfg);
            model.record_feedback(&features, manual_level);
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

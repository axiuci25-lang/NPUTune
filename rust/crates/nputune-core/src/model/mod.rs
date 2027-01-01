//! 智能策略的小模型（0.2.0）：
//! - 骨干：内嵌的 ONNX 小型 GRU（hidden=16，约 6.3KB），由 ONNX Runtime (ort, load-dynamic) 单步推理；
//! - 输出层：线性 (16 + 14) -> 5，权重由 Rust 保存并在线做 SGD 微调；
//! - 初始权重来自 python/train_offline.py 的离线预训练（内嵌 last_layer_init.json）；
//! - 可解释性：保存最近一次各档概率、文字原因、输入特征贡献度与最近若干次决策历史；
//! - 在线学习：用户手动纠正是强标签（立即学习并写入经验回放）；自动决策只作为弱教师反馈。

use crate::controller::{LoadClass, FEATURE_DIM, FEATURE_LABELS};
use anyhow::{anyhow, Context, Result};
use ort::environment::Environment;
use ort::ep::{CPU, OpenVINO};
use ort::session::Session;
use ort::value::Tensor;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Instant;

pub const HIDDEN: usize = 16;
/// GRU 隐状态 16 维 + 状态特征 14 维
pub const LAST_IN_DIM: usize = HIDDEN + FEATURE_DIM;
pub const OUT_DIM: usize = 5;
pub const HISTORY_CAP: usize = 24;
pub const REPLAY_CAP: usize = 64;

const MODEL_BYTES: &[u8] = include_bytes!("../../assets/nputune_gru_h16.onnx");
const INIT_LAST_LAYER: &str = include_str!("../../assets/last_layer_init.json");
const MODEL_FILE_NAME: &str = "nputune_gru_h16.onnx";
const MODEL_VERSION: &str = "gru-h16-v2";

static ORT_ENV: OnceLock<Result<&'static Environment, String>> = OnceLock::new();

#[cfg(windows)]
fn add_runtime_dll_dir(dll: &Path) {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn SetDllDirectoryW(path: *const u16) -> i32;
    }
    if let Some(dir) = dll.parent() {
        let mut w: Vec<u16> = OsStr::new(dir).encode_wide().collect();
        w.push(0);
        unsafe {
            SetDllDirectoryW(w.as_ptr());
        }
        // 也让子进程/后续 LoadLibrary 优先搜索运行库目录
        let old = std::env::var("PATH").unwrap_or_default();
        let dir_s = dir.to_string_lossy();
        if !old.to_lowercase().contains(&dir_s.to_lowercase()) {
            std::env::set_var("PATH", format!("{dir_s};{old}"));
        }
    }
}

#[cfg(not(windows))]
fn add_runtime_dll_dir(_dll: &Path) {}

fn ensure_ort(dll: &Path) -> Result<&'static Environment> {
    let r = ORT_ENV.get_or_init(|| {
        add_runtime_dll_dir(dll);
        let env = ort::init_from(dll)
            .map_err(|e| format!("{e}"))?
            .build()
            .map_err(|e| format!("{e}"))?;
        // 环境是进程全局的，泄漏保存以保证生命周期覆盖整个进程
        Ok(Box::leak(Box::new(env)) as &'static Environment)
    });
    match r {
        Ok(e) => Ok(*e),
        Err(e) => Err(anyhow!("ONNX Runtime 初始化失败: {e}")),
    }
}

#[derive(Debug, Clone, Deserialize)]
struct InitJson {
    input_dim: usize,
    output_dim: usize,
    weights: Vec<Vec<f32>>,
    bias: Vec<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistLayer {
    pub version: u32,
    pub input_dim: usize,
    pub output_dim: usize,
    pub weights: Vec<Vec<f32>>,
    pub bias: Vec<f32>,
    #[serde(default)]
    pub updates: u64,
    #[serde(default)]
    pub samples: u64,
    #[serde(default)]
    pub manual_samples: u64,
    #[serde(default)]
    pub auto_samples: u64,
    #[serde(default)]
    pub updates_manual: u64,
    #[serde(default)]
    pub updates_auto: u64,
    #[serde(default)]
    pub reset_count: u64,
}

/// 输入特征对“当前最高概率档位”的线性贡献（用于界面解释）
#[derive(Debug, Clone, Serialize)]
pub struct FeatureContribution {
    pub key: String,
    pub label: String,
    pub value: String,
    pub weight: f32,
    pub contribution: f32,
}

/// 最近一次决策记录（界面「决策历史」）
#[derive(Debug, Clone, Serialize)]
pub struct DecisionRecord {
    pub ts_ms: u64,
    pub level: u8,
    pub source: String,
    pub heuristic: u8,
    pub model_suggested: Option<u8>,
    pub probs: Vec<f32>,
    pub reason: String,
    pub load_name: String,
    pub manual: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelStatus {
    pub ready: bool,
    pub version: String,
    pub backbone: String,
    pub device: String,
    pub warmup: bool,
    pub samples: u64,
    pub updates: u64,
    pub manual_samples: u64,
    pub auto_samples: u64,
    pub updates_manual: u64,
    pub updates_auto: u64,
    pub replay_size: usize,
    pub loss_ema: f32,
    pub loss_start: f32,
    pub loss_delta: f32,
    pub last_loss: f32,
    pub infer_us: f32,
    /// 最近一次推理耗时（微秒）
    pub last_infer_us: u64,
    /// 本进程累计完成的模型推理次数（用于界面如实展示 NPU 是否真的在跑模型）
    pub infer_count: u64,
    pub last_probs: Vec<f32>,
    pub param_drift: f32,
    pub reset_count: u64,
    pub manual_boost_ticks: u32,
    pub last_reason: String,
    pub last_contributions: Vec<FeatureContribution>,
    pub history: Vec<DecisionRecord>,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ModelOutput {
    pub probs: [f32; OUT_DIM],
    pub suggested_level: u8,
    pub infer_us: u64,
    pub reason: String,
}

pub struct PolicyModel {
    session: Session,
    device: String,
    h: [f32; HIDDEN],
    w: [[f32; LAST_IN_DIM]; OUT_DIM],
    b: [f32; OUT_DIM],
    data_dir: PathBuf,
    samples: u64,
    pub(crate) updates: u64,
    manual_samples: u64,
    auto_samples: u64,
    updates_manual: u64,
    updates_auto: u64,
    reset_count: u64,
    loss_ema: f32,
    loss_start: Option<f32>,
    infer_us_ema: f32,
    last_infer_us: u64,
    infer_count: u64,
    last_probs: [f32; OUT_DIM],
    last_loss: f32,
    last_reason: String,
    last_contributions: Vec<FeatureContribution>,
    history: VecDeque<DecisionRecord>,
    replay: VecDeque<([f32; LAST_IN_DIM], u8)>,
    manual_boost_ticks: u32,
    dirty_updates: u64,
}

impl PolicyModel {
    fn build_session(env: &'static Environment, model_path: &Path, npu: bool) -> Result<Session> {
        let builder = Session::builder(env)
            .map_err(|e| anyhow!("ort builder: {e}"))?
            .with_optimization_level(ort::session::builder::GraphOptimizationLevel::Level3)
            .map_err(|e| anyhow!("ort opt: {e}"))?;
        let builder = if npu {
            builder
                .with_execution_providers([OpenVINO::default().with_device_type("NPU").build()])
                .map_err(|e| anyhow!("ort openvino npu ep: {e}"))?
        } else {
            builder
                .with_execution_providers([CPU::default().build()])
                .map_err(|e| anyhow!("ort cpu ep: {e}"))?
        };
        builder
            .with_intra_threads(1)
            .map_err(|e| anyhow!("ort threads: {e}"))?
            .commit_from_file(model_path)
            .map_err(|e| anyhow!("加载 ONNX 模型失败: {e}"))
    }

    pub fn new(data_dir: &Path, ort_dll: &Path) -> Result<Self> {
        let env = ensure_ort(ort_dll)?;
        fs::create_dir_all(data_dir).ok();

        // 把内嵌模型写到数据目录，便于 ONNX Runtime 从文件加载
        let model_path = data_dir.join(MODEL_FILE_NAME);
        fs::write(&model_path, MODEL_BYTES).with_context(|| "写出内嵌 ONNX 模型失败")?;

        // 优先把 GRU 小模型编译到 Intel NPU（ONNX Runtime OpenVINO Execution Provider，
        // device_type=NPU）；如果运行库缺少 NPU 插件或驱动不可用，再回退到 CPU 单线程，
        // 并把真实执行设备写进模型状态，界面不虚报。
        let (w, b, persisted) = Self::load_weights(data_dir)?;
        let (session, device) = match Self::build_session(env, &model_path, true) {
            Ok(s) => (s, "NPU · OpenVINO NPU 插件（AI Boost）".to_string()),
            Err(_) => {
                let s = Self::build_session(env, &model_path, false)
                    .map_err(|e| anyhow!("加载 ONNX 模型失败（NPU 与 CPU 均不可用）: {e}"))?;
                (s, "CPU · ONNX Runtime CPU EP · 1 线程（NPU 不可用回退）".to_string())
            }
        };
        Ok(Self {
            session,
            device,
            h: [0.0; HIDDEN],
            w,
            b,
            data_dir: data_dir.to_path_buf(),
            samples: persisted.samples,
            updates: persisted.updates,
            manual_samples: persisted.manual_samples,
            auto_samples: persisted.auto_samples,
            updates_manual: persisted.updates_manual,
            updates_auto: persisted.updates_auto,
            reset_count: persisted.reset_count,
            loss_ema: 0.0,
            loss_start: None,
            infer_us_ema: 0.0,
            last_infer_us: 0,
            infer_count: 0,
            last_probs: [0.2; OUT_DIM],
            last_loss: 0.0,
            last_reason: "等待首次推理".into(),
            last_contributions: Vec::new(),
            history: VecDeque::new(),
            replay: VecDeque::new(),
            manual_boost_ticks: 0,
            dirty_updates: 0,
        })
    }

    /// 当前会话实际使用的推理设备描述（例如 `NPU · OpenVINO NPU 插件（AI Boost）`）。
    pub fn device(&self) -> &str {
        &self.device
    }

    /// 是否真正运行在 NPU 上（CPU 回退描述中包含“NPU 不可用回退”，需排除）。
    pub fn runs_on_npu(&self) -> bool {
        self.device.contains("NPU") && !self.device.contains("回退")
    }

    fn init_layer_from_embedded() -> ([[f32; LAST_IN_DIM]; OUT_DIM], [f32; OUT_DIM]) {
        let parsed: InitJson = serde_json::from_str(INIT_LAST_LAYER).expect("内嵌初始权重 JSON 损坏");
        assert_eq!(parsed.input_dim, LAST_IN_DIM, "离线训练的策略头维度与 Rust 侧不一致");
        assert_eq!(parsed.output_dim, OUT_DIM);
        let mut w = [[0.0f32; LAST_IN_DIM]; OUT_DIM];
        for (i, row) in parsed.weights.iter().enumerate().take(OUT_DIM) {
            for (j, v) in row.iter().enumerate().take(LAST_IN_DIM) {
                w[i][j] = *v;
            }
        }
        let mut b = [0.0f32; OUT_DIM];
        for (i, v) in parsed.bias.iter().enumerate().take(OUT_DIM) {
            b[i] = *v;
        }
        (w, b)
    }

    fn load_weights(data_dir: &Path) -> Result<([[f32; LAST_IN_DIM]; OUT_DIM], [f32; OUT_DIM], PersistLayer)> {
        let p = data_dir.join("model_last_layer.json");
        let (w0, b0) = Self::init_layer_from_embedded();
        let blank = PersistLayer {
            version: 2,
            input_dim: LAST_IN_DIM,
            output_dim: OUT_DIM,
            weights: Vec::new(),
            bias: Vec::new(),
            updates: 0,
            samples: 0,
            manual_samples: 0,
            auto_samples: 0,
            updates_manual: 0,
            updates_auto: 0,
            reset_count: 0,
        };
        if let Ok(s) = fs::read_to_string(&p) {
            if let Ok(mut pl) = serde_json::from_str::<PersistLayer>(&s) {
                // 旧版本（LSTM 20 维输入）的持久化权重与 GRU 结构不兼容，自动忽略并回到新初值
                if pl.input_dim == LAST_IN_DIM && pl.output_dim == OUT_DIM && pl.weights.len() == OUT_DIM {
                    let (mut w, mut b) = (w0, b0);
                    for i in 0..OUT_DIM {
                        for j in 0..LAST_IN_DIM {
                            if let Some(v) = pl.weights[i].get(j) {
                                if v.is_finite() {
                                    w[i][j] = *v;
                                }
                            }
                        }
                        if let Some(v) = pl.bias.get(i) {
                            if v.is_finite() {
                                b[i] = *v;
                            }
                        }
                    }
                    pl.weights = Vec::new();
                    pl.bias = Vec::new();
                    return Ok((w, b, pl));
                }
            }
        }
        Ok((w0, b0, blank))
    }

    pub fn save(&self) {
        let pl = PersistLayer {
            version: 2,
            input_dim: LAST_IN_DIM,
            output_dim: OUT_DIM,
            weights: self.w.iter().map(|r| r.to_vec()).collect(),
            bias: self.b.to_vec(),
            updates: self.updates,
            samples: self.samples,
            manual_samples: self.manual_samples,
            auto_samples: self.auto_samples,
            updates_manual: self.updates_manual,
            updates_auto: self.updates_auto,
            reset_count: self.reset_count,
        };
        if let Ok(s) = serde_json::to_string(&pl) {
            let _ = fs::write(self.data_dir.join("model_last_layer.json"), s);
        }
    }

    pub fn maybe_save(&mut self) {
        if self.dirty_updates >= 25 {
            self.save();
            self.dirty_updates = 0;
        }
    }

    /// 重置在线微调：恢复离线预训练权重并清空经验回放 / 决策历史
    pub fn reset(&mut self) {
        let (w, b) = Self::init_layer_from_embedded();
        self.w = w;
        self.b = b;
        self.samples = 0;
        self.updates = 0;
        self.manual_samples = 0;
        self.auto_samples = 0;
        self.updates_manual = 0;
        self.updates_auto = 0;
        self.loss_ema = 0.0;
        self.loss_start = None;
        self.last_loss = 0.0;
        self.last_probs = [0.2; OUT_DIM];
        self.last_reason = "已重置为离线预训练权重".into();
        self.last_contributions.clear();
        self.history.clear();
        self.replay.clear();
        self.manual_boost_ticks = 0;
        self.reset_count += 1;
        self.h = [0.0; HIDDEN];
        self.save();
    }

    fn reset_state(&mut self) {
        self.h = [0.0; HIDDEN];
    }

    /// 出错后清空循环状态，避免脏隐状态继续传播
    pub fn reset_state_public(&mut self) {
        self.reset_state();
    }

    /// ONNX GRU 推理一步，返回隐状态 h（作为最后线性层的输入前半部分）
    fn run_backbone(&mut self, features: &[f32; FEATURE_DIM]) -> Result<[f32; HIDDEN]> {
        let feat = Tensor::<f32>::from_array(([1i64, 1, FEATURE_DIM as i64], features.to_vec()))
            .map_err(|e| anyhow!("构建 features 张量失败: {e}"))?;
        let h_in = Tensor::<f32>::from_array(([1i64, 1, HIDDEN as i64], self.h.to_vec()))
            .map_err(|e| anyhow!("构建 h_in 张量失败: {e}"))?;

        let outputs = self
            .session
            .run(ort::inputs![
                "features" => feat,
                "h_in" => h_in
            ])
            .map_err(|e| anyhow!("ONNX 推理失败: {e}"))?;

        let mut h = [0.0f32; HIDDEN];
        {
            let (_, yh) = outputs["y_h"]
                .try_extract_tensor::<f32>()
                .map_err(|e| anyhow!("读取 y_h 失败: {e}"))?;
            if yh.len() < HIDDEN {
                return Err(anyhow!("y_h 元素数量异常: {}", yh.len()));
            }
            for i in 0..HIDDEN {
                let v = yh[i];
                if !v.is_finite() {
                    return Err(anyhow!("GRU 输出出现非有限值"));
                }
                h[i] = v;
            }
        }
        self.h = h;
        Ok(h)
    }

    fn build_last_input(h: &[f32; HIDDEN], features: &[f32; FEATURE_DIM]) -> [f32; LAST_IN_DIM] {
        let mut x = [0.0f32; LAST_IN_DIM];
        x[..HIDDEN].copy_from_slice(h);
        x[HIDDEN..].copy_from_slice(features);
        x
    }

    fn logits(&self, x: &[f32; LAST_IN_DIM]) -> [f32; OUT_DIM] {
        let mut l = [0.0f32; OUT_DIM];
        for i in 0..OUT_DIM {
            let mut s = self.b[i];
            for j in 0..LAST_IN_DIM {
                s += self.w[i][j] * x[j];
            }
            l[i] = s;
        }
        l
    }

    fn softmax(logits: &[f32; OUT_DIM]) -> [f32; OUT_DIM] {
        let m = logits.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        let mut e = [0.0f32; OUT_DIM];
        let mut sum = 0.0;
        for i in 0..OUT_DIM {
            let v = (logits[i] - m).exp();
            e[i] = v;
            sum += v;
        }
        if !sum.is_finite() || sum <= 0.0 {
            return [0.2; OUT_DIM];
        }
        for v in e.iter_mut() {
            *v /= sum;
        }
        e
    }

    fn format_feature_value(key: &str, v: f32) -> String {
        match key {
            "npu_util" | "cpu_util" | "gpu_3d" | "video_codec" | "battery" => format!("{v:.1}%"),
            "package_power" => format!("{v:.1} W"),
            "temp" => format!("{v:.1} °C"),
            "temp_margin" => format!("{v:+.1} °C"),
            "on_ac" => if v >= 0.5 { "插电" } else { "电池" }.to_string(),
            "min_level" | "max_level" => format!("{:.0} 档", v),
            "load_class" => LoadClass::from_id(v.round().clamp(0.0, 5.0) as u8).name().to_string(),
            "npu_active" | "gpu_active" => if v >= 0.5 { "是" } else { "否" }.to_string(),
            _ => format!("{v:.2}"),
        }
    }

    /// 计算“最高概率档位”相对其余档位平均权重的线性贡献，取绝对值最大的 6 个特征
    fn explain(
        &self,
        x: &[f32; LAST_IN_DIM],
        raw: &[f32; FEATURE_DIM],
        probs: &[f32; OUT_DIM],
        top: usize,
    ) -> Vec<FeatureContribution> {
        let mut out = Vec::new();
        for j in 0..FEATURE_DIM {
            let idx = HIDDEN + j;
            let mut others = 0.0f32;
            for i in 0..OUT_DIM {
                if i != top {
                    others += self.w[i][idx];
                }
            }
            others /= (OUT_DIM - 1) as f32;
            let diff = self.w[top][idx] - others;
            let contribution = diff * x[idx];
            let (key, label) = FEATURE_LABELS[j];
            out.push(FeatureContribution {
                key: key.to_string(),
                label: label.to_string(),
                value: Self::format_feature_value(key, raw[j]),
                weight: round4(diff),
                contribution: round4(contribution),
            });
        }
        let _ = probs;
        out.sort_by(|a, b| b.contribution.abs().partial_cmp(&a.contribution.abs()).unwrap_or(std::cmp::Ordering::Equal));
        out.truncate(6);
        out
    }

    /// 一次前向：ONNX GRU 骨干 + Rust 线性输出层，并生成可解释特征贡献
    pub fn infer(&mut self, features: &[f32; FEATURE_DIM], raw: &[f32; FEATURE_DIM]) -> Result<ModelOutput> {
        let t0 = Instant::now();
        let h = match self.run_backbone(features) {
            Ok(h) => h,
            Err(e) => {
                self.reset_state();
                return Err(e);
            }
        };
        let x = Self::build_last_input(&h, features);
        let logits = self.logits(&x);
        if logits.iter().any(|v| !v.is_finite()) {
            self.reset_state();
            return Err(anyhow!("策略输出层出现非有限值"));
        }
        let probs = Self::softmax(&logits);
        let (idx, top_p) = probs
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
            .unwrap_or((2, &0.2));
        let us = t0.elapsed().as_micros() as u64;
        self.infer_us_ema = if self.infer_us_ema == 0.0 {
            us as f32
        } else {
            self.infer_us_ema * 0.9 + us as f32 * 0.1
        };
        self.last_infer_us = us;
        self.infer_count = self.infer_count.saturating_add(1);
        self.last_probs = probs;
        self.last_contributions = self.explain(&x, raw, &probs, idx);
        let reason = format!(
            "GRU 概率最高：{} 档（{:.0}%）",
            level_name((idx + 1) as u8),
            top_p * 100.0
        );
        self.last_reason = reason.clone();
        Ok(ModelOutput { probs, suggested_level: (idx + 1) as u8, infer_us: us, reason })
    }

    pub fn set_last_reason(&mut self, reason: impl Into<String>) {
        self.last_reason = reason.into();
    }

    pub fn push_history(&mut self, rec: DecisionRecord) {
        if self.history.len() >= HISTORY_CAP {
            self.history.pop_front();
        }
        self.history.push_back(rec);
    }

    /// 在线微调：对最后线性层做一步带 L2 的 softmax 交叉熵 SGD
    fn sgd_step(&mut self, x: &[f32; LAST_IN_DIM], target_idx: usize, lr: f32, weight: f32) -> f32 {
        let logits = self.logits(x);
        let p = Self::softmax(&logits);
        let loss = -(p[target_idx].max(1e-6)).ln();
        if self.loss_start.is_none() {
            self.loss_start = Some(loss);
        }
        let mut grad = [0.0f32; OUT_DIM];
        for i in 0..OUT_DIM {
            grad[i] = (p[i] - if i == target_idx { 1.0 } else { 0.0 }) * weight;
        }
        let l2 = 1e-4f32;
        for i in 0..OUT_DIM {
            for j in 0..LAST_IN_DIM {
                self.w[i][j] -= lr * (grad[i] * x[j] + l2 * self.w[i][j]);
            }
            self.b[i] -= lr * grad[i];
        }
        self.updates += 1;
        self.dirty_updates += 1;
        self.last_loss = loss;
        self.loss_ema = if self.loss_ema == 0.0 { loss } else { self.loss_ema * 0.95 + loss * 0.05 };
        loss
    }

    /// 自动决策的弱反馈：用启发式目标作为弱教师信号（权重 0.25；用户手动纠正后的 20 个周期内提升到 0.45）
    /// 同时轮转回放一条手动反馈样本（权重 0.6），避免用户偏好被时间冲淡。
    pub fn auto_update(&mut self, features: &[f32; FEATURE_DIM], target_level: u8, lr: f32) {
        let x = Self::build_last_input(&self.h, features);
        let target = (target_level.clamp(1, 5) - 1) as usize;
        let boost = if self.manual_boost_ticks > 0 {
            self.manual_boost_ticks -= 1;
            0.45
        } else {
            0.25
        };
        self.sgd_step(&x, target, lr, boost);
        self.auto_samples += 1;
        self.updates_auto += 1;

        if let Some((fx, lv)) = self.replay.pop_front() {
            self.sgd_step(&fx, lv as usize, lr, 0.6);
            self.updates_manual += 1;
            self.replay.push_back((fx, lv));
        }
        self.maybe_save();
    }

    /// 用户手动纠正是强标签：立即做一步强权重 SGD（1.5x 学习率、权重 1.5），写入经验回放并开启短期定向学习
    pub fn manual_feedback(&mut self, features: &[f32; FEATURE_DIM], level: u8, lr: f32) {
        let x = Self::build_last_input(&self.h, features);
        let target = (level.clamp(1, 5) - 1) as usize;
        self.sgd_step(&x, target, lr * 1.5, 1.5);
        self.manual_samples += 1;
        self.updates_manual += 1;
        if self.replay.len() >= REPLAY_CAP {
            self.replay.pop_front();
        }
        self.replay.push_back((x, target as u8));
        self.manual_boost_ticks = 20;
        self.maybe_save();
    }

    pub fn param_drift(&self) -> f32 {
        let (w0, b0) = Self::init_layer_from_embedded();
        let mut sum = 0.0f64;
        for i in 0..OUT_DIM {
            for j in 0..LAST_IN_DIM {
                let d = (self.w[i][j] - w0[i][j]) as f64;
                sum += d * d;
            }
            let d = (self.b[i] - b0[i]) as f64;
            sum += d * d;
        }
        (sum.sqrt() as f32 * 10000.0).round() / 10000.0
    }

    pub fn status(&self, onnx_ready: bool, warmup_ticks: u64, error: Option<String>) -> ModelStatus {
        let loss_start = self.loss_start.unwrap_or(0.0);
        ModelStatus {
            ready: onnx_ready,
            version: MODEL_VERSION.into(),
            backbone: "ONNX GRU(16) + Rust 线性输出层在线微调".into(),
            device: self.device.clone(),
            warmup: self.updates < warmup_ticks,
            samples: self.samples,
            updates: self.updates,
            manual_samples: self.manual_samples,
            auto_samples: self.auto_samples,
            updates_manual: self.updates_manual,
            updates_auto: self.updates_auto,
            replay_size: self.replay.len(),
            loss_ema: round4(self.loss_ema),
            loss_start: round4(loss_start),
            loss_delta: round4(self.loss_ema - loss_start),
            last_loss: round4(self.last_loss),
            infer_us: round1(self.infer_us_ema),
            last_infer_us: self.last_infer_us,
            infer_count: self.infer_count,
            last_probs: self.last_probs.iter().map(|v| round3(*v)).collect(),
            param_drift: self.param_drift(),
            reset_count: self.reset_count,
            manual_boost_ticks: self.manual_boost_ticks,
            last_reason: self.last_reason.clone(),
            last_contributions: self.last_contributions.clone(),
            history: self.history.iter().cloned().collect(),
            error,
        }
    }
}

pub fn level_name(level: u8) -> &'static str {
    match level {
        1 => "1 极省电",
        2 => "2 省电",
        3 => "3 均衡",
        4 => "4 性能",
        _ => "5 极性能",
    }
}

fn round4(v: f32) -> f32 {
    (v * 10000.0).round() / 10000.0
}
fn round3(v: f32) -> f32 {
    (v * 1000.0).round() / 1000.0
}
fn round1(v: f32) -> f32 {
    (v * 10.0).round() / 10.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_init_layer_is_valid() {
        let (w, b) = PolicyModel::init_layer_from_embedded();
        assert_eq!(w.len(), OUT_DIM);
        assert_eq!(w[0].len(), LAST_IN_DIM);
        assert!(w.iter().flatten().all(|v| v.is_finite()));
        assert!(b.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn softmax_sums_to_one_and_stable() {
        let p = PolicyModel::softmax(&[1000.0, 0.0, 1.0, -1.0, 2.0]);
        let s: f32 = p.iter().sum();
        assert!((s - 1.0).abs() < 1e-5);
        assert!(p[0] > 0.99);
        let p2 = PolicyModel::softmax(&[f32::NAN, 0.0, 0.0, 0.0, 0.0]);
        assert!(p2.iter().all(|v| v.is_finite()));
    }

    fn ort_dll_path() -> Option<PathBuf> {
        if let Ok(p) = std::env::var("NPUTUNE_ORT_DLL") {
            let p = PathBuf::from(p);
            if p.exists() {
                return Some(p);
            }
        }
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let fallbacks = [
            manifest_dir.join("../../../build/ort_npu_runtime/onnxruntime.dll"),
            PathBuf::from(
                r"C:\Users\Administrator\DoubaoWork\tools\ort_nuget\runtimes\win-x64\native\onnxruntime.dll",
            ),
        ];
        fallbacks.into_iter().find(|p| p.exists())
    }

    #[test]
    fn onnx_gru_forward_and_online_update() {
        let Some(dll) = ort_dll_path() else {
            eprintln!("skip: onnxruntime.dll 不在，跳过 ONNX 推理测试");
            return;
        };
        let dir = std::env::temp_dir().join(format!("nputune_test_model_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut m = PolicyModel::new(&dir, &dll).expect("模型加载失败");
        println!("PolicyModel device = {}", m.device);
        assert!(m.device.contains("NPU") || m.device.contains("CPU"), "设备描述异常");
        let f = [0.6, 0.4, 0.5, -0.2, 0.3, 1.0, 0.9, 0.0, 1.0, 0.4, 0.05, 0.0, 1.0, 0.0];
        let raw = [60.0, 14.0, 48.0, 32.0, 30.0, 1.0, 90.0, 1.0, 5.0, 2.0, 5.0, 0.0, 1.0, 0.0];
        let out1 = m.infer(&f, &raw).expect("推理失败");
        assert!(out1.suggested_level >= 1 && out1.suggested_level <= 5);
        let s: f32 = out1.probs.iter().sum();
        assert!((s - 1.0).abs() < 1e-4, "probs sum={s}");
        assert_eq!(m.last_contributions.len(), 6, "应输出 6 个主要特征贡献");
        // 连续两次同一输入隐状态应变化（说明 GRU h 反馈生效）
        let h1 = m.h;
        let _ = m.infer(&f, &raw).unwrap();
        assert!(m.h != h1);
        // 自动弱反馈 + 手动强反馈
        for _ in 0..8 {
            let _ = m.infer(&f, &raw).unwrap();
            m.auto_update(&f, 3, 0.03);
        }
        let before_manual = m.w[0][0];
        m.manual_feedback(&f, 5, 0.03);
        assert_eq!(m.manual_samples, 1);
        assert_eq!(m.updates_manual >= 1, true);
        assert!(m.manual_boost_ticks == 20);
        assert!(m.w[0][0] != before_manual, "手动反馈应立即改变权重");
        assert!(m.param_drift() > 0.0);
        assert!(m.status(true, 8, None).last_contributions.len() == 6);
        let updates = m.updates;
        m.save();
        let m2 = PolicyModel::new(&dir, &dll).expect("重新加载失败");
        assert_eq!(m2.updates, updates);
        assert_eq!(m2.manual_samples, 1);
        // 重置后恢复初始权重与计数
        let mut m3 = m;
        let init = PolicyModel::init_layer_from_embedded().0;
        m3.reset();
        assert_eq!(m3.w, init);
        assert_eq!(m3.updates, 0);
        assert_eq!(m3.reset_count, 1);
        assert_eq!(m3.param_drift(), 0.0);
        let _ = fs::remove_dir_all(&dir);
    }

    /// 真机 NPU 回归：需要 Intel NPU、ONNX Runtime 1.24 OpenVINO EP 与精简运行库。
    /// 由 `scripts/test-npu.ps1` 通过 `--ignored` 显式运行；没有 NPU 的机器不会在默认测试里误报。
    #[test]
    #[ignore = "需要 Intel NPU 与 OpenVINO NPU 插件，由 scripts/test-npu.ps1 在真机运行"]
    fn gru_really_runs_on_intel_npu() {
        let dll = ort_dll_path().expect("找不到 onnxruntime.dll：请设置 NPUTUNE_ORT_DLL");
        let dir = std::env::temp_dir().join(format!("nputune_test_npu_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut m = PolicyModel::new(&dir, &dll).expect("NPU 模型加载失败");
        let dev = m.device().to_string();
        println!("PolicyModel device = {dev}");
        assert!(m.runs_on_npu(), "GRU 未运行在 NPU 上，实际设备：{dev}");
        assert!(dev.contains("OpenVINO"), "设备描述缺少 OpenVINO：{dev}");
        let f = [0.6, 0.4, 0.5, -0.2, 0.3, 1.0, 0.9, 0.0, 1.0, 0.4, 0.05, 0.0, 1.0, 0.0];
        let raw = [60.0, 14.0, 48.0, 32.0, 30.0, 1.0, 90.0, 1.0, 5.0, 2.0, 5.0, 0.0, 1.0, 0.0];
        for _ in 0..3 {
            let out = m.infer(&f, &raw).expect("NPU 推理失败");
            assert!((1..=5).contains(&out.suggested_level));
            let sum: f32 = out.probs.iter().sum();
            assert!((sum - 1.0).abs() < 1e-4, "NPU 概率和异常: {sum}");
            assert!(out.probs.iter().all(|v| v.is_finite()));
        }
        let st = m.status(true, 0, None);
        assert!(st.device.contains("NPU"), "状态中的设备不是 NPU: {}", st.device);
        let _ = fs::remove_dir_all(&dir);
    }
}

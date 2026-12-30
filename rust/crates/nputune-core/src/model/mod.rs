//! 智能策略的小模型：
//! - 骨干：内嵌的 ONNX 小型 LSTM（hidden=16，约 7.5KB），由 ONNX Runtime (ort, load-dynamic) 推理；
//! - 输出层：线性 20->5（LSTM 隐状态 16 维 + 4 维状态特征），权重由 Rust 保存并在线做 SGD 微调；
//! - 初始权重来自 python/train_offline.py 的离线预训练（内嵌 last_layer_init.json）。

use anyhow::{anyhow, Context, Result};
use ort::environment::Environment;
use ort::session::Session;
use ort::value::Tensor;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Instant;

pub const HIDDEN: usize = 16;
pub const LAST_IN_DIM: usize = 20;
pub const OUT_DIM: usize = 5;

const MODEL_BYTES: &[u8] = include_bytes!("../../assets/nputune_lstm_h16.onnx");
const INIT_LAST_LAYER: &str = include_str!("../../assets/last_layer_init.json");

static ORT_ENV: OnceLock<Result<&'static Environment, String>> = OnceLock::new();

fn ensure_ort(dll: &Path) -> Result<&'static Environment> {
    let r = ORT_ENV.get_or_init(|| {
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
    pub updates: u64,
    pub samples: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelStatus {
    pub ready: bool,
    pub version: String,
    pub backbone: String,
    pub warmup: bool,
    pub samples: u64,
    pub updates: u64,
    pub replay_size: usize,
    pub loss_ema: f32,
    pub infer_us: f32,
    pub last_probs: Vec<f32>,
    pub last_loss: f32,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ModelOutput {
    pub probs: [f32; 5],
    pub suggested_level: u8,
    pub infer_us: u64,
}

pub struct PolicyModel {
    session: Session,
    h: [f32; HIDDEN],
    c: [f32; HIDDEN],
    w: [[f32; LAST_IN_DIM]; OUT_DIM],
    b: [f32; OUT_DIM],
    data_dir: PathBuf,
    samples: u64,
    pub(crate) updates: u64,
    loss_ema: f32,
    infer_us_ema: f32,
    last_probs: [f32; OUT_DIM],
    last_loss: f32,
    replay: VecDeque<([f32; LAST_IN_DIM], u8)>,
    dirty_updates: u64,
}

impl PolicyModel {
    pub fn new(data_dir: &Path, ort_dll: &Path) -> Result<Self> {
        let env = ensure_ort(ort_dll)?;
        fs::create_dir_all(data_dir).ok();

        // 把内嵌模型写到数据目录，便于 ONNX Runtime 从文件加载
        let model_path = data_dir.join("nputune_lstm_h16.onnx");
        fs::write(&model_path, MODEL_BYTES).with_context(|| "写出内嵌 ONNX 模型失败")?;

        let session = Session::builder(env)
            .map_err(|e| anyhow!("ort builder: {e}"))?
            .with_optimization_level(ort::session::builder::GraphOptimizationLevel::Level3)
            .map_err(|e| anyhow!("ort opt: {e}"))?
            .with_intra_threads(1)
            .map_err(|e| anyhow!("ort threads: {e}"))?
            .commit_from_file(&model_path)
            .map_err(|e| anyhow!("加载 ONNX 模型失败: {e}"))?;

        let (w, b, updates, samples) = Self::load_weights(data_dir)?;
        Ok(Self {
            session,
            h: [0.0; HIDDEN],
            c: [0.0; HIDDEN],
            w,
            b,
            data_dir: data_dir.to_path_buf(),
            samples,
            updates,
            loss_ema: 0.0,
            infer_us_ema: 0.0,
            last_probs: [0.2; OUT_DIM],
            last_loss: 0.0,
            replay: VecDeque::new(),
            dirty_updates: 0,
        })
    }

    fn init_layer_from_embedded() -> ([[f32; LAST_IN_DIM]; OUT_DIM], [f32; OUT_DIM]) {
        let parsed: InitJson = serde_json::from_str(INIT_LAST_LAYER).expect("内嵌初始权重 JSON 损坏");
        assert_eq!(parsed.input_dim, LAST_IN_DIM);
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

    fn load_weights(data_dir: &Path) -> Result<([[f32; LAST_IN_DIM]; OUT_DIM], [f32; OUT_DIM], u64, u64)> {
        let p = data_dir.join("model_last_layer.json");
        if let Ok(s) = fs::read_to_string(&p) {
            if let Ok(pl) = serde_json::from_str::<PersistLayer>(&s) {
                if pl.input_dim == LAST_IN_DIM && pl.output_dim == OUT_DIM && pl.weights.len() == OUT_DIM {
                    let (mut w, mut b) = Self::init_layer_from_embedded();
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
                    return Ok((w, b, pl.updates, pl.samples));
                }
            }
        }
        let (w, b) = Self::init_layer_from_embedded();
        Ok((w, b, 0, 0))
    }

    pub fn save(&self) {
        let pl = PersistLayer {
            version: 1,
            input_dim: LAST_IN_DIM,
            output_dim: OUT_DIM,
            weights: self.w.iter().map(|r| r.to_vec()).collect(),
            bias: self.b.to_vec(),
            updates: self.updates,
            samples: self.samples,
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

    /// 重置在线微调：恢复离线预训练权重并清空经验回放
    pub fn reset(&mut self) {
        let (w, b) = Self::init_layer_from_embedded();
        self.w = w;
        self.b = b;
        self.samples = 0;
        self.updates = 0;
        self.loss_ema = 0.0;
        self.last_loss = 0.0;
        self.replay.clear();
        self.h = [0.0; HIDDEN];
        self.c = [0.0; HIDDEN];
        self.save();
    }

    fn reset_state(&mut self) {
        self.h = [0.0; HIDDEN];
        self.c = [0.0; HIDDEN];
    }

    /// 出错后清空循环状态，避免脏隐状态继续传播
    pub fn reset_state_public(&mut self) {
        self.reset_state();
    }

    /// ONNX 推理一步，返回 LSTM 隐状态（作为最后线性层的输入前半部分）
    fn run_backbone(&mut self, features: &[f32; 10]) -> Result<[f32; HIDDEN]> {
        let feat = Tensor::<f32>::from_array(([1i64, 1, 10], features.to_vec()))
            .map_err(|e| anyhow!("构建 features 张量失败: {e}"))?;
        let h_in = Tensor::<f32>::from_array(([1i64, 1, HIDDEN as i64], self.h.to_vec()))
            .map_err(|e| anyhow!("构建 h_in 张量失败: {e}"))?;
        let c_in = Tensor::<f32>::from_array(([1i64, 1, HIDDEN as i64], self.c.to_vec()))
            .map_err(|e| anyhow!("构建 c_in 张量失败: {e}"))?;

        let outputs = self
            .session
            .run(ort::inputs![
                "features" => feat,
                "h_in" => h_in,
                "c_in" => c_in
            ])
            .map_err(|e| anyhow!("ONNX 推理失败: {e}"))?;

        let mut h = [0.0f32; HIDDEN];
        let mut c = [0.0f32; HIDDEN];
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
                    return Err(anyhow!("LSTM 输出出现非有限值"));
                }
                h[i] = v;
            }
        }
        {
            let (_, yc) = outputs["y_c"]
                .try_extract_tensor::<f32>()
                .map_err(|e| anyhow!("读取 y_c 失败: {e}"))?;
            if yc.len() < HIDDEN {
                return Err(anyhow!("y_c 元素数量异常: {}", yc.len()));
            }
            for i in 0..HIDDEN {
                let v = yc[i];
                c[i] = if v.is_finite() { v } else { 0.0 };
            }
        }
        self.h = h;
        self.c = c;
        Ok(h)
    }

    fn build_last_input(h: &[f32; HIDDEN], features: &[f32; 10]) -> [f32; LAST_IN_DIM] {
        let mut x = [0.0f32; LAST_IN_DIM];
        x[..HIDDEN].copy_from_slice(h);
        // 拼接 4 维状态特征：NPU 利用率、CPU Package 封装功耗、温度、CPU 利用率
        x[16] = features[0];
        x[17] = features[1];
        x[18] = features[2];
        x[19] = features[4];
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

    /// 一次前向：ONNX LSTM 骨干 + Rust 线性输出层
    pub fn infer(&mut self, features: &[f32; 10]) -> Result<ModelOutput> {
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
        let (idx, _) = probs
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
        self.last_probs = probs;
        Ok(ModelOutput { probs, suggested_level: (idx + 1) as u8, infer_us: us })
    }

    /// 在线微调：对最后线性层做一步带 L2 的 softmax 交叉熵 SGD
    fn sgd_step(&mut self, x: &[f32; LAST_IN_DIM], target_idx: usize, lr: f32, weight: f32) -> f32 {
        let logits = self.logits(x);
        let p = Self::softmax(&logits);
        let loss = -(p[target_idx].max(1e-6)).ln();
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

    /// 使用启发式目标档位（1..5）在线更新最后线性层
    pub fn online_update(&mut self, features: &[f32; 10], target_level: u8, lr: f32) {
        let h = self.h;
        let x = Self::build_last_input(&h, features);
        let target = (target_level.clamp(1, 5) - 1) as usize;
        self.sgd_step(&x, target, lr, 1.0);
        self.samples += 1;

        // 经验回放：混入一条用户手动反馈样本（半权重）
        if let Some((fx, lv)) = self.replay.pop_front() {
            self.sgd_step(&fx, lv as usize, lr, 0.5);
            self.replay.push_back((fx, lv));
        }
        self.maybe_save();
    }

    /// 记录用户手动设定档位的反馈（用于在线个性化）
    pub fn record_feedback(&mut self, features: &[f32; 10], level: u8) {
        // 注意：反馈需要与当前 LSTM 隐状态拼接；这里用最近一次前向的隐状态
        let x = Self::build_last_input(&self.h, features);
        if self.replay.len() >= 64 {
            self.replay.pop_front();
        }
        self.replay.push_back((x, (level.clamp(1, 5) - 1) as u8));
    }

    pub fn status(&self, onnx_ready: bool, warmup_ticks: u64, error: Option<String>) -> ModelStatus {
        ModelStatus {
            ready: onnx_ready,
            version: "lstm-h16-v1".into(),
            backbone: "ONNX LSTM(16) + Rust 线性输出层在线微调".into(),
            warmup: self.updates < warmup_ticks,
            samples: self.samples,
            updates: self.updates,
            replay_size: self.replay.len(),
            loss_ema: round4(self.loss_ema),
            infer_us: round1(self.infer_us_ema),
            last_probs: self.last_probs.iter().map(|v| round3(*v)).collect(),
            last_loss: round4(self.last_loss),
            error,
        }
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
        let fallback = PathBuf::from(
            r"C:\Users\Administrator\DoubaoWork\tools\ort_nuget\runtimes\win-x64\native\onnxruntime.dll",
        );
        if fallback.exists() {
            Some(fallback)
        } else {
            None
        }
    }

    #[test]
    fn onnx_lstm_forward_and_online_update() {
        let Some(dll) = ort_dll_path() else {
            eprintln!("skip: onnxruntime.dll 不在，跳过 ONNX 推理测试");
            return;
        };
        let dir = std::env::temp_dir().join(format!("nputune_test_model_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut m = PolicyModel::new(&dir, &dll).expect("模型加载失败");
        let f = [0.6, 0.4, 0.5, -0.2, 0.3, 1.0, 0.9, 0.0, 1.0, 0.66];
        let out1 = m.infer(&f).expect("推理失败");
        assert_eq!(out1.suggested_level >= 1 && out1.suggested_level <= 5, true);
        let s: f32 = out1.probs.iter().sum();
        assert!((s - 1.0).abs() < 1e-4, "probs sum={s}");
        // 连续两次同一输入隐状态应变化（说明 h/c 反馈生效）
        let h1 = m.h;
        let _ = m.infer(&f).unwrap();
        assert!(m.h != h1);
        // 在线更新若干次以后权重应该变化并能保存/恢复
        for _ in 0..10 {
            let _ = m.infer(&f).unwrap();
            m.online_update(&f, 4, 0.05);
        }
        assert_eq!(m.samples, 10);
        m.save();
        let m2 = PolicyModel::new(&dir, &dll).expect("重新加载失败");
        assert_eq!(m2.updates, m.updates);
        let _ = fs::remove_dir_all(&dir);
    }
}

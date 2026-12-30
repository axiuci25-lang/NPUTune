//! 采样后端抽象：真实 Windows 后端与模拟后端实现同一接口。

pub mod mock;
#[cfg(windows)]
pub mod windows;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProcessNpu {
    pub pid: u32,
    pub name: String,
    pub util_pct: f32,
}

/// 一次采样的所有指标。缺失的指标用 None 表示，面板显示为 N/A，绝不编造。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Sample {
    pub ts_ms: u64,
    pub backend: String,
    pub npu_present: bool,
    pub npu_util_pct: f32,
    /// Intel NPU 专属功耗（W）：Windows 无公开接口，真实后端恒为 None
    pub npu_power_w: Option<f32>,
    /// NPU 频率（MHz）：Windows 无公开接口，真实后端恒为 None
    pub npu_freq_mhz: Option<f32>,
    /// CPU 封装总功耗（Intel RAPL PKG 域，W）：CPU 核心 + 核显/非核心 + 内存控制器等封装内总功耗。
    /// 与 LibreHardwareMonitor 的 "CPU Package" 传感器同源（MSR_PKG_ENERGY_STATUS / PDH rapl_*_pkg）。
    pub package_power_w: Option<f32>,
    /// CPU 核心域功耗（Intel RAPL PP0 / LHM "CPU Cores"，W）
    pub cores_power_w: Option<f32>,
    /// 核显 / 非核心域功耗（Intel RAPL PP1，LHM 在 Windows 上归类到 GPU，W）
    pub graphics_power_w: Option<f32>,
    /// 内存域功耗（Intel RAPL DRAM，LHM "CPU Memory"，W）
    pub dram_power_w: Option<f32>,
    /// 系统热区温度（摄氏度，来自 Windows Thermal Zone 计数器，不是 NPU 专用温度）
    pub temp_c: Option<f32>,
    pub cpu_util_pct: f32,
    /// GPU 3D 引擎利用率（PDH GPU Engine engtype_3D，取各引擎实例最大值，%）
    pub gpu_3d_pct: Option<f32>,
    /// 视频编解码引擎利用率（engtype_VideoDecode / VideoEncode / VideoProcessing 的合计最大值，%）
    pub video_codec_pct: Option<f32>,
    pub on_ac: bool,
    pub battery_pct: Option<f32>,
    pub npu_processes: Vec<ProcessNpu>,
    /// 额外说明（例如后端降级原因）
    pub notes: Vec<String>,
}

/// 一次调控动作：档位映射到具体可控旋钮
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Action {
    pub level: u8,
    /// "best-power-efficiency" | "balanced" | "best-performance"
    pub overlay: String,
    /// 是否对 NPU 活跃进程开启效率模式（EcoQoS）
    pub ecoqos: bool,
}

impl Action {
    pub fn from_level(level: u8) -> Self {
        let level = level.clamp(1, 5);
        let overlay = match level {
            1 | 2 => "best-power-efficiency",
            3 => "balanced",
            _ => "best-performance",
        };
        Self { level, overlay: overlay.into(), ecoqos: level <= 2 }
    }
}

pub trait Backend: Send {
    fn name(&self) -> String;
    fn sample(&mut self) -> anyhow::Result<Sample>;
    /// 应用调控动作。真实后端只会使用系统公开接口。
    fn apply(&mut self, action: &Action) -> anyhow::Result<()>;
    /// 恢复初始状态（退出或切换后端时调用）
    fn restore(&mut self);
    /// 模拟后端场景切换；真实后端忽略
    fn set_scenario(&mut self, _scenario: &str) {}
    /// 当前模拟场景
    fn scenario(&self) -> Option<String> {
        None
    }
    /// 取出自上次调用以来产生的事件日志（例如电源子设置复制/恢复），由引擎写入 JSONL
    fn drain_events(&mut self) -> Vec<String> {
        Vec::new()
    }
}

pub fn now_ms() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

pub fn create_backend(kind: &str, scenario: &str) -> Box<dyn Backend> {
    if kind == "mock" {
        Box::new(mock::MockBackend::new(scenario))
    } else {
        #[cfg(windows)]
        {
            Box::new(windows::WindowsBackend::new())
        }
        #[cfg(not(windows))]
        {
            Box::new(mock::MockBackend::new(scenario))
        }
    }
}

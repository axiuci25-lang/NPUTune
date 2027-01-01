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

/// 软件功耗目标启用的处理器限制档（写入当前原电源方案的 SUB_PROCESSOR 子设置）。
/// 实测本机（Core Ultra 7 256V / 8 核 / 卓越性能）关键结论：
/// - 默认 boost mode=2（激进睿频）时 PROCTHROTTLEMAX 会被睿频抬高，单靠最大状态上限几乎压不住功耗；
/// - 关闭睿频（boost mode=0）后最大状态才真正生效：满核约 10.4 W；
/// - 关闭睿频 + 核心上限 25%（约 2 核）+ 最大状态 20%：4 核 CPU 满载封装约 5.5 W（两次真机压测 5.49–5.50 W），最接近 5 W 目标；
/// - 核心上限 15%（约 1 核）+ 最大状态 15%：约 3.8 W，用于 4.65 W 以下的更低目标（按最近实测档位选择）。
/// 这些是 Windows 公开电源方案接口下的软件近似档位，不是硬件寄存器限幅。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct CpuCapProfile {
    /// PROCTHROTTLEMAX（%），最小处理器状态固定写 5%
    pub max_pct: u8,
    /// CPMAXCORES / CPMINCORES（%）
    pub cores_pct: u8,
    /// 处理器性能提升模式（be337238-...）：0=关闭，1=启用（限制档），2=激进（系统默认）
    pub boost_mode: u8,
}

impl CpuCapProfile {
    /// 按功耗目标（W）选择实测最接近的软件处理器档位；0 表示关闭目标，返回 None。
    pub fn for_target_w(target_w: f32) -> Option<Self> {
        if !target_w.is_finite() || target_w <= 0.0 {
            return None;
        }
        // 实测档位表：按“到实测满载功耗的距离最近”选择（分界点取相邻两档中点）
        const TIERS: [(f32, u8, u8, u8); 5] = [
            (3.8, 15, 15, 0),
            (5.5, 20, 25, 0),
            (10.4, 100, 100, 0),
            (24.1, 60, 100, 1),
            (24.8, 80, 100, 1),
        ];
        let mut best = TIERS[0];
        let mut best_dist = (target_w - best.0).abs();
        for tier in TIERS.iter().skip(1) {
            let dist = (target_w - tier.0).abs();
            if dist < best_dist - 1e-6 {
                best = *tier;
                best_dist = dist;
            }
        }
        Some(Self { max_pct: best.1, cores_pct: best.2, boost_mode: best.3 })
    }

    /// 档位 1–5 直接映射到当前电源方案的处理器设置（只控处理器频率/睿频/核心上限，
    /// 不切换基础电源方案，不触碰亮度、息屏、睡眠、硬盘、电池、PCIe、按钮等任何设置）。
    /// 5 档为满血：返回 None 表示恢复原方案处理器设置、不施加限制。
    pub fn for_level(level: u8) -> Option<Self> {
        Some(match level.clamp(1, 5) {
            1 => Self { max_pct: 15, cores_pct: 15, boost_mode: 0 },
            2 => Self { max_pct: 20, cores_pct: 25, boost_mode: 0 },
            3 => Self { max_pct: 100, cores_pct: 100, boost_mode: 0 },
            4 => Self { max_pct: 60, cores_pct: 100, boost_mode: 1 },
            _ => return None,
        })
    }

    /// 实测 4 核 CPU 满载时的封装功耗近似值（W），仅用于界面/日志如实说明软件档位预期。
    pub fn expected_full_load_w(&self) -> f32 {
        match (self.max_pct, self.cores_pct, self.boost_mode) {
            (15, 15, 0) => 3.8,
            (20, 25, 0) => 5.5,
            (100, 100, 0) => 10.4,
            (60, 100, 1) => 24.1,
            (80, 100, 1) => 24.8,
            _ => 0.0,
        }
    }

    /// 面向界面的简短描述，例如「最大处理器状态 20% · 核心上限 25% · 睿频关闭」。
    pub fn label(&self) -> String {
        let mut parts = vec![format!("最大处理器状态 {}%", self.max_pct)];
        if self.cores_pct < 100 {
            parts.push(format!("核心上限 {}%", self.cores_pct));
        }
        parts.push(
            match self.boost_mode {
                0 => "睿频关闭",
                1 => "睿频受限",
                _ => "睿频开启",
            }
            .to_string(),
        );
        parts.join(" · ")
    }

    fn sanitized(self) -> Self {
        Self {
            max_pct: self.max_pct.clamp(5, 100),
            cores_pct: self.cores_pct.clamp(5, 100),
            boost_mode: self.boost_mode.min(4),
        }
    }
}

/// 一次调控动作：档位映射到具体可控旋钮
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Action {
    pub level: u8,
    /// 是否对 NPU 活跃进程开启效率模式（EcoQoS）
    pub ecoqos: bool,
    /// 1–5 档对应的处理器限制档（5 档为 None＝恢复原方案处理器设置）
    pub level_cap: Option<CpuCapProfile>,
    /// 软件功耗目标超限时启用的处理器限制档；None 表示按档位自身的处理器限制档执行
    #[serde(default)]
    pub cpu_cap: Option<CpuCapProfile>,
}

impl Action {
    pub fn from_level(level: u8) -> Self {
        let level = level.clamp(1, 5);
        Self {
            level,
            ecoqos: level <= 2,
            level_cap: CpuCapProfile::for_level(level),
            cpu_cap: None,
        }
    }

    /// 在指定档位动作基础上附带处理器限制档作为软件功耗目标的强化旋钮。
    pub fn from_level_with_cpu_cap(level: u8, cpu_cap: Option<CpuCapProfile>) -> Self {
        let mut a = Self::from_level(level);
        a.cpu_cap = cpu_cap.map(CpuCapProfile::sanitized);
        a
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

pub fn create_backend(kind: &str, scenario: &str, data_dir: &std::path::Path) -> Box<dyn Backend> {
    if kind == "mock" {
        Box::new(mock::MockBackend::new(scenario))
    } else {
        #[cfg(windows)]
        {
            Box::new(windows::WindowsBackend::new(data_dir))
        }
        #[cfg(not(windows))]
        {
            let _ = data_dir;
            Box::new(mock::MockBackend::new(scenario))
        }
    }
}

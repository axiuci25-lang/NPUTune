//! 智能调控规则引擎（与 python/train_offline.py 中的启发式保持一致）。
//! 0.2.0 起：输入特征扩展到 14 维，并引入 6 类负载识别（空闲 / 轻办公 / NPU 推理 / 视频编解码 / 游戏图形 / 编译渲染）。

use crate::backend::Sample;
use crate::config::Config;

pub const FEATURE_DIM: usize = 14;
pub const LEVELS: usize = 5;
/// 负载类别数量
pub const LOAD_CLASSES: usize = 6;

/// 负载类别（专项场景识别，输入来自 NPU / CPU / GPU 3D / 视频编解码引擎信号）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadClass {
    Idle = 0,
    LightOffice = 1,
    NpuInference = 2,
    VideoCodec = 3,
    Graphics = 4,
    Compute = 5,
}

impl LoadClass {
    pub fn from_sample(sample: &Sample) -> Self {
        let npu = sample.npu_util_pct.clamp(0.0, 100.0);
        let cpu = sample.cpu_util_pct.clamp(0.0, 100.0);
        let gpu = sample.gpu_3d_pct.unwrap_or(0.0).clamp(0.0, 100.0);
        let video = sample.video_codec_pct.unwrap_or(0.0).clamp(0.0, 100.0);
        // NPU 活跃优先识别为 NPU 推理；随后按视频编解码、图形 3D、CPU 重载排序
        if npu >= 8.0 {
            Self::NpuInference
        } else if video >= 12.0 {
            Self::VideoCodec
        } else if gpu >= 18.0 {
            Self::Graphics
        } else if cpu >= 60.0 {
            Self::Compute
        } else if npu >= 3.0 || cpu >= 12.0 || gpu >= 4.0 || video >= 3.0 {
            Self::LightOffice
        } else {
            Self::Idle
        }
    }

    pub fn id(self) -> u8 {
        self as u8
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::LightOffice => "office",
            Self::NpuInference => "npu",
            Self::VideoCodec => "video",
            Self::Graphics => "graphics",
            Self::Compute => "compute",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Idle => "空闲",
            Self::LightOffice => "轻办公",
            Self::NpuInference => "NPU 推理",
            Self::VideoCodec => "视频编解码",
            Self::Graphics => "游戏 / 图形",
            Self::Compute => "编译 / 渲染",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Idle => "NPU/CPU/GPU 均接近空闲，保持区间最低档省电",
            Self::LightOffice => "低强度日常办公/网页负载，保持均衡偏省电",
            Self::NpuInference => "检测到 NPU 引擎活跃，按利用率与性能下限选档",
            Self::VideoCodec => "视频解码/编码/处理引擎活跃，保持均衡档位",
            Self::Graphics => "GPU 3D 引擎活跃，倾向高性能档位",
            Self::Compute => "CPU 持续高负载（编译/渲染），倾向高性能档位",
        }
    }

    pub fn from_id(id: u8) -> Self {
        match id {
            1 => Self::LightOffice,
            2 => Self::NpuInference,
            3 => Self::VideoCodec,
            4 => Self::Graphics,
            5 => Self::Compute,
            _ => Self::Idle,
        }
    }
}

/// 输入特征的中文名（用于模型页「输入特征与贡献」解释）
pub const FEATURE_LABELS: [(&str, &str); FEATURE_DIM] = [
    ("npu_util", "NPU 利用率"),
    ("package_power", "CPU 封装功耗"),
    ("temp", "热区温度"),
    ("temp_margin", "温度裕量"),
    ("cpu_util", "CPU 利用率"),
    ("on_ac", "插电状态"),
    ("battery", "电池电量"),
    ("min_level", "区间下限"),
    ("max_level", "区间上限"),
    ("load_class", "负载类型"),
    ("gpu_3d", "GPU 3D 负载"),
    ("video_codec", "视频编解码负载"),
    ("npu_active", "NPU 活跃标记"),
    ("gpu_active", "图形活跃标记"),
];

#[derive(Debug, Clone)]
pub struct HeuristicState {
    pub prev_util: f32,
    pub initialized: bool,
}

impl Default for HeuristicState {
    fn default() -> Self {
        Self { prev_util: 0.0, initialized: false }
    }
}

pub fn load_type(util: f32) -> u8 {
    if util < 5.0 {
        0
    } else if util < 25.0 {
        1
    } else if util < 60.0 {
        2
    } else {
        3
    }
}

pub fn temp_or_default(sample: &Sample) -> f32 {
    sample.temp_c.unwrap_or(45.0)
}

pub fn build_features(sample: &Sample, cfg: &Config) -> [f32; FEATURE_DIM] {
    let util = sample.npu_util_pct.clamp(0.0, 100.0);
    // CPU Package（封装总功耗）与 LibreHardwareMonitor 的 "CPU Package" 同源
    let pkg_w = sample.package_power_w.unwrap_or(0.0).clamp(0.0, 45.0);
    let temp = temp_or_default(sample);
    let cpu = sample.cpu_util_pct.clamp(0.0, 100.0);
    let battery = sample.battery_pct.unwrap_or(100.0).clamp(0.0, 100.0);
    let gpu = sample.gpu_3d_pct.unwrap_or(0.0).clamp(0.0, 100.0);
    let video = sample.video_codec_pct.unwrap_or(0.0).clamp(0.0, 100.0);
    let class = LoadClass::from_sample(sample);
    [
        util / 100.0,
        pkg_w / 30.0,
        ((temp - 30.0) / 60.0).clamp(0.0, 1.0),
        ((temp - cfg.temp_wall_c) / 20.0).clamp(-1.0, 1.0),
        cpu / 100.0,
        if sample.on_ac { 1.0 } else { 0.0 },
        battery / 100.0,
        (cfg.min_level as f32 - 1.0) / 4.0,
        (cfg.max_level as f32 - 1.0) / 4.0,
        class.id() as f32 / (LOAD_CLASSES as f32 - 1.0),
        gpu / 100.0,
        video / 100.0,
        if util >= 5.0 { 1.0 } else { 0.0 },
        if gpu >= 15.0 { 1.0 } else { 0.0 },
    ]
}

/// 原始信号展示值（与特征顺序一致，用于 UI / 日志 / 解释）
pub fn feature_raw_values(sample: &Sample, cfg: &Config) -> [f32; FEATURE_DIM] {
    let util = sample.npu_util_pct.clamp(0.0, 100.0);
    let pkg_w = sample.package_power_w.unwrap_or(0.0).clamp(0.0, 45.0);
    let temp = temp_or_default(sample);
    let cpu = sample.cpu_util_pct.clamp(0.0, 100.0);
    let battery = sample.battery_pct.unwrap_or(100.0).clamp(0.0, 100.0);
    let gpu = sample.gpu_3d_pct.unwrap_or(0.0).clamp(0.0, 100.0);
    let video = sample.video_codec_pct.unwrap_or(0.0).clamp(0.0, 100.0);
    let class = LoadClass::from_sample(sample);
    [
        util,
        pkg_w,
        temp,
        cfg.temp_wall_c - temp,
        cpu,
        if sample.on_ac { 1.0 } else { 0.0 },
        battery,
        cfg.min_level as f32,
        cfg.max_level as f32,
        class.id() as f32,
        gpu,
        video,
        if util >= 5.0 { 1.0 } else { 0.0 },
        if gpu >= 15.0 { 1.0 } else { 0.0 },
    ]
}

/// 启发式目标档位（1..5），整体倾向「均衡」：
/// - 空闲 -> 最低档；轻办公 -> 至少 2 档；视频编解码 -> 至少 3 档；
///   游戏/图形、编译/渲染 -> 至少 4 档（有负载时受性能下限约束）
/// - NPU 推理按 NPU/CPU 负载给基础档位；负载突增时加一档（快响应）
/// - 非插电/低电量时降档（省电）
/// - 超过温度墙时降档，超出 5°C 及以上直接压到最低档
pub fn heuristic_level(sample: &Sample, cfg: &Config, state: &mut HeuristicState) -> u8 {
    let util = sample.npu_util_pct.clamp(0.0, 100.0);
    let cpu = sample.cpu_util_pct.clamp(0.0, 100.0);
    let temp = temp_or_default(sample);
    let battery = sample.battery_pct.unwrap_or(100.0);
    let delta = if state.initialized { util - state.prev_util } else { 0.0 };
    state.prev_util = util;
    state.initialized = true;

    let min_lvl = cfg.min_level as f32;
    let floor = cfg.perf_floor as f32;
    let wall = cfg.temp_wall_c;
    let class = LoadClass::from_sample(sample);

    let mut lvl: f32;
    match class {
        LoadClass::Idle => {
            lvl = min_lvl;
        }
        LoadClass::LightOffice => {
            lvl = 2.0;
        }
        LoadClass::VideoCodec => {
            lvl = 3.0;
        }
        LoadClass::Graphics | LoadClass::Compute => {
            lvl = floor.max(4.0);
        }
        LoadClass::NpuInference => {
            let load_score = (util / 100.0) * 0.75 + (cpu / 100.0) * 0.25;
            lvl = 1.0 + load_score * 4.0;
            if delta > 25.0 {
                lvl += 1.0;
            }
            if util >= 30.0 {
                lvl = lvl.max(floor);
            }
        }
    }
    if !matches!(class, LoadClass::Idle) {
        if !sample.on_ac {
            lvl -= 0.8;
        }
        if battery < 25.0 {
            lvl -= 0.5;
        }
    }
    let over = temp - wall;
    if over >= 5.0 {
        lvl = min_lvl;
    } else if over > 0.0 {
        lvl -= 1.0 + over * 0.2;
    }
    let rounded = (lvl + 0.5).floor() as i32;
    rounded.clamp(cfg.min_level as i32, cfg.max_level as i32) as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::Sample;

    fn sample(util: f32, temp: f32, on_ac: bool) -> Sample {
        Sample {
            npu_util_pct: util,
            package_power_w: Some(14.0),
            temp_c: Some(temp),
            cpu_util_pct: util * 0.3,
            gpu_3d_pct: Some(0.0),
            video_codec_pct: Some(0.0),
            on_ac,
            battery_pct: Some(if on_ac { 100.0 } else { 60.0 }),
            npu_present: true,
            ..Default::default()
        }
    }

    #[test]
    fn idle_goes_to_min_bound() {
        let cfg = Config { min_level: 1, max_level: 5, ..Default::default() };
        let mut st = HeuristicState::default();
        assert_eq!(heuristic_level(&sample(0.5, 42.0, true), &cfg, &mut st), 1);
    }

    #[test]
    fn heavy_load_respects_perf_floor_and_bounds() {
        let cfg = Config { min_level: 1, max_level: 5, perf_floor: 3, ..Default::default() };
        let mut st = HeuristicState::default();
        let lvl = heuristic_level(&sample(85.0, 55.0, true), &cfg, &mut st);
        assert!(lvl >= 3 && lvl <= 5, "lvl={}", lvl);
    }

    #[test]
    fn thermal_wall_forces_min_level() {
        let cfg = Config { min_level: 1, max_level: 5, temp_wall_c: 80.0, ..Default::default() };
        let mut st = HeuristicState::default();
        let lvl = heuristic_level(&sample(90.0, 86.0, true), &cfg, &mut st);
        assert_eq!(lvl, 1);
    }

    #[test]
    fn bounds_are_hard_limits() {
        let cfg = Config { min_level: 2, max_level: 4, ..Default::default() };
        let mut st = HeuristicState::default();
        let lvl = heuristic_level(&sample(100.0, 50.0, true), &cfg, &mut st);
        assert!((2..=4).contains(&lvl), "lvl={}", lvl);
    }

    #[test]
    fn battery_mode_saves_more_than_ac() {
        let cfg = Config { min_level: 1, max_level: 5, perf_floor: 3, ..Default::default() };
        let mut s1 = HeuristicState::default();
        let mut s2 = HeuristicState::default();
        let ac = heuristic_level(&sample(45.0, 50.0, true), &cfg, &mut s1);
        let bat = heuristic_level(&sample(45.0, 50.0, false), &cfg, &mut s2);
        assert!(bat <= ac);
    }

    #[test]
    fn load_classes_cover_specialized_scenarios() {
        let mut s = sample(0.0, 42.0, true);
        s.cpu_util_pct = 2.0;
        assert_eq!(LoadClass::from_sample(&s), LoadClass::Idle);

        s.cpu_util_pct = 20.0;
        assert_eq!(LoadClass::from_sample(&s), LoadClass::LightOffice);

        s = sample(35.0, 45.0, true);
        assert_eq!(LoadClass::from_sample(&s), LoadClass::NpuInference);

        s = sample(0.0, 45.0, true);
        s.cpu_util_pct = 18.0;
        s.video_codec_pct = Some(55.0);
        assert_eq!(LoadClass::from_sample(&s), LoadClass::VideoCodec);

        s.video_codec_pct = Some(0.0);
        s.gpu_3d_pct = Some(70.0);
        assert_eq!(LoadClass::from_sample(&s), LoadClass::Graphics);

        s.gpu_3d_pct = Some(4.0);
        s.cpu_util_pct = 88.0;
        assert_eq!(LoadClass::from_sample(&s), LoadClass::Compute);
    }

    #[test]
    fn balanced_heuristic_maps_load_classes_to_levels() {
        let cfg = Config { min_level: 1, max_level: 5, perf_floor: 3, ..Default::default() };
        let mut s = sample(0.0, 45.0, true);
        s.cpu_util_pct = 20.0;
        let mut st = HeuristicState::default();
        assert_eq!(heuristic_level(&s, &cfg, &mut st), 2, "轻办公应为均衡偏省电 2 档");

        s.cpu_util_pct = 15.0;
        s.video_codec_pct = Some(60.0);
        let mut st = HeuristicState::default();
        assert_eq!(heuristic_level(&s, &cfg, &mut st), 3, "视频编解码应为均衡 3 档");

        s.video_codec_pct = Some(0.0);
        s.gpu_3d_pct = Some(75.0);
        s.cpu_util_pct = 30.0;
        let mut st = HeuristicState::default();
        assert_eq!(heuristic_level(&s, &cfg, &mut st), 4, "游戏/图形应倾向高性能 4 档");

        s.gpu_3d_pct = Some(3.0);
        s.cpu_util_pct = 90.0;
        let mut st = HeuristicState::default();
        assert_eq!(heuristic_level(&s, &cfg, &mut st), 4, "编译/渲染应倾向高性能 4 档");
    }
}

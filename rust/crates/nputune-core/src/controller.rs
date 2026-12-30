//! 智能调控规则引擎（与 python/train_offline.py 中的启发式保持一致）。

use crate::backend::Sample;
use crate::config::Config;

pub const FEATURE_DIM: usize = 10;
pub const LEVELS: usize = 5;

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
        load_type(util) as f32 / 3.0,
    ]
}

/// 启发式目标档位（1..5）：
/// - 空闲 -> 最低档
/// - 否则按 NPU/CPU 负载给出基础档位；负载突增时加一档（快响应）
/// - 有负载时不低于性能下限；非插电/低电量时降档（省电优先）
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
    let wall = cfg.temp_wall_c;

    let mut lvl: f32;
    if util < 5.0 && delta < 10.0 {
        lvl = min_lvl;
    } else {
        let load_score = (util / 100.0) * 0.75 + (cpu / 100.0) * 0.25;
        lvl = 1.0 + load_score * 4.0;
        if delta > 25.0 {
            lvl += 1.0;
        }
        if util >= 30.0 {
            lvl = lvl.max(cfg.perf_floor as f32);
        }
        if !sample.on_ac {
            lvl -= 0.8;
        }
        if battery < 25.0 {
            lvl -= 0.5;
        }
        let over = temp - wall;
        if over >= 5.0 {
            lvl = min_lvl;
        } else if over > 0.0 {
            lvl -= 1.0 + over * 0.2;
        }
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
}

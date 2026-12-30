//! 模拟后端：用确定性的合成曲线模拟 NPU 利用率、功耗、温度随档位变化，
//! 用于无 NPU 机器、演示与自动化测试。

use super::{Action, Backend, ProcessNpu, Sample};
use std::time::Instant;

pub struct MockBackend {
    start: Instant,
    scenario: String,
    last_action: Action,
    applied_log: Vec<Action>,
}

impl MockBackend {
    pub fn new(scenario: &str) -> Self {
        Self {
            start: Instant::now(),
            scenario: scenario.to_string(),
            last_action: Action::from_level(3),
            applied_log: Vec::new(),
        }
    }

    fn t(&self) -> f32 {
        self.start.elapsed().as_secs_f32()
    }

    pub fn applied_actions(&self) -> &[Action] {
        &self.applied_log
    }
}

impl Backend for MockBackend {
    fn name(&self) -> String {
        "mock".into()
    }

    fn sample(&mut self) -> anyhow::Result<Sample> {
        let t = self.t();
        // 基础负载波形随场景变化
        let base_util: f32 = match self.scenario.as_str() {
            "idle" | "video" | "game" | "compile" | "office" => 1.0 + 1.2 * (t * 0.7).sin().abs(),
            "heavy" => 82.0 + 10.0 * (t * 1.3).sin(),
            "burst" => {
                // 周期性地从空闲冲到高负载
                let phase = (t % 12.0) / 12.0;
                if phase < 0.45 {
                    2.0
                } else if phase < 0.55 {
                    95.0
                } else {
                    70.0 + 8.0 * (t * 2.0).sin()
                }
            }
            "thermal" => 90.0 + 6.0 * (t * 1.1).sin(),
            // "light" 及未知场景
            _ => {
                let slow = 0.5 + 0.5 * (t * 0.35).sin();
                let pulse = if ((t % 20.0) > 12.0) && ((t % 20.0) < 17.0) { 45.0 } else { 0.0 };
                8.0 + slow * 12.0 + pulse
            }
        };
        let util = base_util.clamp(0.0, 100.0);
        let level = self.last_action.level as f32;

        // 档位越高：同样的负载下封装功耗越高、温度越高
        let power_scale = 0.62 + 0.13 * level; // level1=0.75 ... level5=1.27
        // 专项负载场景：分别点亮视频编解码 / GPU 3D / CPU 重载 / 轻办公信号
        let (gpu_3d, video, cpu_util, drive, temp_base) = match self.scenario.as_str() {
            "video" => (
                6.0,
                (48.0 + 18.0 * (t * 0.8).sin().abs()).clamp(0.0, 100.0),
                (16.0 + 6.0 * (t * 0.6).sin().abs()).clamp(0.0, 100.0),
                46.0,
                40.0,
            ),
            "game" => (
                (58.0 + 24.0 * (t * 1.1).sin().abs()).clamp(0.0, 100.0),
                4.0,
                (36.0 + 10.0 * (t * 0.9).sin().abs()).clamp(0.0, 100.0),
                62.0,
                42.0,
            ),
            "compile" => (
                4.0,
                0.0,
                (82.0 + 12.0 * (t * 0.9).sin().abs()).clamp(0.0, 100.0),
                78.0,
                44.0,
            ),
            "office" => (
                3.0,
                1.0,
                (15.0 + 7.0 * (t * 0.4).sin().abs()).clamp(0.0, 100.0),
                16.0,
                37.0,
            ),
            _ => (
                match self.scenario.as_str() {
                    "heavy" => (35.0 + 12.0 * (t * 0.7).sin().abs()).clamp(0.0, 100.0),
                    "burst" => (util * 0.35).clamp(0.0, 100.0),
                    "thermal" => 28.0,
                    _ => 4.0,
                },
                if self.scenario == "heavy" { 22.0 } else { 0.0 },
                (8.0 + util * 0.35 + 3.0 * (t * 1.7).sin().abs()).clamp(0.0, 100.0),
                util,
                36.0,
            ),
        };
        // CPU Package（封装总功耗）：空闲约 5W，重载约 25–40W，随档位缩放
        let package = (5.4 + drive * 0.28 * power_scale).clamp(3.0, 45.0);
        let cores = package * 0.62;
        let graphics = package * 0.10;
        let dram = package * 0.06;
        let temp = if self.scenario == "thermal" {
            (88.0 + 1.5 * (t * 0.9).sin()).clamp(25.0, 100.0)
        } else {
            (temp_base + drive * 0.22 * power_scale + 1.2 * (t * 0.5).sin()).clamp(25.0, 100.0)
        };

        let processes = if util > 3.0 {
            vec![
                ProcessNpu {
                    pid: 4242,
                    name: "mock_npu_app.exe".into(),
                    util_pct: (util * 0.72).min(100.0),
                },
                ProcessNpu {
                    pid: 5150,
                    name: "mock_assistant.exe".into(),
                    util_pct: (util * 0.28).min(100.0),
                },
            ]
        } else {
            vec![]
        };

        Ok(Sample {
            ts_ms: super::now_ms(),
            backend: "mock".into(),
            npu_present: true,
            npu_util_pct: util,
            // 模拟后端同样不伪造真实 NPU 功耗/频率读数：字段保持 None，
            // 但用 package_power_w 体现档位对功耗的影响（测试可验证方向正确）。
            npu_power_w: None,
            npu_freq_mhz: None,
            package_power_w: Some(round2(package)),
            cores_power_w: Some(round2(cores)),
            graphics_power_w: Some(round2(graphics)),
            dram_power_w: Some(round2(dram)),
            temp_c: Some(round2(temp)),
            cpu_util_pct: round2(cpu_util),
            gpu_3d_pct: Some(round2(gpu_3d)),
            video_codec_pct: Some(round2(video)),
            on_ac: true,
            battery_pct: Some(100.0),
            npu_processes: processes,
            notes: vec![format!("mock scenario={}", self.scenario)],
        })
    }

    fn apply(&mut self, action: &Action) -> anyhow::Result<()> {
        self.last_action = action.clone();
        self.applied_log.push(action.clone());
        if self.applied_log.len() > 64 {
            self.applied_log.remove(0);
        }
        Ok(())
    }

    fn restore(&mut self) {
        self.last_action = Action::from_level(3);
    }

    fn set_scenario(&mut self, scenario: &str) {
        self.scenario = scenario.to_string();
        self.start = Instant::now();
    }

    fn scenario(&self) -> Option<String> {
        Some(self.scenario.clone())
    }
}

fn round2(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

//! 配置读写：%DATA_DIR%/config.json

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// "smart" 智能调整 | "manual" 手动档位
    pub mode: String,
    /// 手动模式档位 1..5
    pub manual_level: u8,
    /// 智能模式允许调的最低档位
    pub min_level: u8,
    /// 智能模式允许调的最高档位
    pub max_level: u8,
    /// 温度墙（摄氏度）
    pub temp_wall_c: f32,
    /// 性能下限档位（有负载时至少保持）
    pub perf_floor: u8,
    /// 开机自启
    pub autostart: bool,
    /// 关闭窗口时最小化到托盘
    pub minimize_to_tray: bool,
    /// 主题：system / light / dark
    pub theme: String,
    /// 配置版本：0/缺失 = 旧版（默认 1 秒采样），1 = 默认 3 秒采样并支持 0.5–300 秒自定义
    pub config_version: u32,
    /// 采样间隔（毫秒），0.25–300 秒
    pub sample_interval_ms: u64,
    /// 后端：real（真实 Windows 指标）| mock（模拟，用于无 NPU 机器或演示）
    pub backend: String,
    /// 模拟后端场景：idle / light / heavy / burst / thermal
    pub mock_scenario: String,
    /// 是否把采样写入 JSONL 日志
    pub log_samples: bool,
    /// 在线微调学习率
    pub model_learning_rate: f32,
    /// 封装功耗目标（W）：0 = 关闭；>0 时作为智能/手动档位的软件上限目标（0.5–45.0 W，0.1 W 步进）。
    /// Windows 没有公开接口写入 Intel NPU 硬功耗上限；该值是面板策略目标，超目标会降档并告警。
    pub power_target_w: f32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            mode: "smart".into(),
            manual_level: 3,
            min_level: 1,
            max_level: 5,
            temp_wall_c: 80.0,
            perf_floor: 3,
            autostart: false,
            minimize_to_tray: true,
            theme: "system".into(),
            config_version: 1,
            sample_interval_ms: 3000,
            backend: "real".into(),
            mock_scenario: "light".into(),
            log_samples: true,
            model_learning_rate: 0.03,
            power_target_w: 0.0,
        }
    }
}

impl Config {
    pub fn sanitize(&mut self) {
        if self.mode != "smart" && self.mode != "manual" {
            self.mode = "smart".into();
        }
        self.min_level = self.min_level.clamp(1, 5);
        self.max_level = self.max_level.clamp(1, 5);
        if self.min_level > self.max_level {
            std::mem::swap(&mut self.min_level, &mut self.max_level);
        }
        self.manual_level = self.manual_level.clamp(1, 5);
        self.perf_floor = self.perf_floor.clamp(1, 5);
        self.temp_wall_c = self.temp_wall_c.clamp(55.0, 100.0);
        self.sample_interval_ms = self.sample_interval_ms.clamp(250, 300_000);
        if self.backend != "real" && self.backend != "mock" {
            self.backend = "real".into();
        }
        if self.theme != "system" && self.theme != "light" && self.theme != "dark" {
            self.theme = "system".into();
        }
        if self.model_learning_rate <= 0.0 || self.model_learning_rate > 0.5 {
            self.model_learning_rate = 0.03;
        }
        if self.power_target_w.is_finite() {
            if self.power_target_w > 0.0 {
                self.power_target_w = (self.power_target_w * 10.0).round() / 10.0;
                self.power_target_w = self.power_target_w.clamp(0.5, 45.0);
            } else {
                self.power_target_w = 0.0;
            }
        } else {
            self.power_target_w = 0.0;
        }
    }

    pub fn path(data_dir: &Path) -> PathBuf {
        data_dir.join("config.json")
    }

    pub fn load(data_dir: &Path) -> Self {
        let p = Self::path(data_dir);
        match fs::read_to_string(&p) {
            Ok(s) => match serde_json::from_str::<serde_json::Value>(&s) {
                Ok(raw) => {
                    let had_version = raw.get("config_version").is_some();
                    match serde_json::from_value::<Config>(raw) {
                        Ok(mut c) => {
                            // 旧配置迁移：旧默认 1 秒采样偏频繁（每秒推理+刷新界面），统一迁到 3 秒；
                            // 迁移只做一次，之后用户在设置里手动选择 1 秒会保留。
                            if !had_version {
                                if c.sample_interval_ms == 1000 {
                                    c.sample_interval_ms = 3000;
                                }
                                c.config_version = 1;
                                c.sanitize();
                                let _ = c.save(data_dir);
                            }
                            c.sanitize();
                            c
                        }
                        Err(_) => Self::default(),
                    }
                }
                Err(_) => Self::default(),
            },
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self, data_dir: &Path) -> Result<()> {
        fs::create_dir_all(data_dir).with_context(|| format!("创建数据目录失败: {}", data_dir.display()))?;
        let s = serde_json::to_string_pretty(self)?;
        fs::write(Self::path(data_dir), s)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_config_migrates_sampling_once() {
        let dir = std::env::temp_dir().join(format!("nputune_cfg_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        // 旧版配置：没有 config_version，采样 1000ms
        fs::write(
            Config::path(&dir),
            r#"{"mode":"smart","manual_level":3,"min_level":1,"max_level":5,"sample_interval_ms":1000,"backend":"real","theme":"system"}"#,
        )
        .unwrap();
        let c1 = Config::load(&dir);
        assert_eq!(c1.sample_interval_ms, 3000, "旧默认 1 秒应迁移为 3 秒");
        assert_eq!(c1.config_version, 1);
        assert!(Config::path(&dir).exists());
        let saved = fs::read_to_string(Config::path(&dir)).unwrap();
        assert!(saved.contains("\"config_version\": 1"));
        assert!(saved.contains("\"sample_interval_ms\": 3000"));
        // 用户之后显式改回 1000ms：已有版本号，不再迁移
        let mut c2 = c1.clone();
        c2.sample_interval_ms = 1000;
        c2.save(&dir).unwrap();
        let c3 = Config::load(&dir);
        assert_eq!(c3.sample_interval_ms, 1000, "用户显式选择的 1 秒应保留");
        // 新范围：允许最长 300 秒，超界夹紧
        let mut c4 = Config::default();
        c4.sample_interval_ms = 999_999;
        c4.sanitize();
        assert_eq!(c4.sample_interval_ms, 300_000);
        let _ = fs::remove_dir_all(&dir);
    }
}

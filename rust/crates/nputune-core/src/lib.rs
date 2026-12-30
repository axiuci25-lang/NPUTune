//! NPUTune 核心库：对前端暴露插件框架、采样后端、智能调控与 JNI 接口。

pub mod backend;
pub mod config;
pub mod controller;
pub mod engine;
pub mod jni_api;
pub mod logging;
pub mod model;
pub mod plugin;

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

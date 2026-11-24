//! UnifyChat 核心：四个 AI 编程工具的会话聚合（纯 Rust，无 UI 依赖）
//!
//! 模块结构：
//! - `providers`  CodeBuddy / Trae / DSH / OpenCode 适配器（统一 trait）
//! - `sqlcipher`  SQLCipher 4 纯 Rust 解密（Trae 新版加密库）
//! - `store`      rusqlite 索引库（FTS5 全文搜索）
//! - `scanner`    增量扫描调度
//! - `cloud`      云端项目识别 / 下载 / 积分不足中断用户选择
//! - `resume`     跳回原工具（LaunchSpec）
//! - `migration`  跨工具上下文导出 / 注入

pub mod cloud;
pub mod common;
pub mod keyfind;
pub mod migration;
pub mod paths;
pub mod providers;
pub mod resume;
pub mod scanner;
pub mod sqlcipher;
pub mod store;

use std::sync::{Mutex, OnceLock};

/// 全局配置（密钥 / 命令覆盖 / Cookie），由 UI 设置页写入
#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub trae_key: Option<String>,
    pub cmd_codebuddy: Option<String>,
    pub cmd_opencode: Option<String>,
    pub cmd_dsh: Option<String>,
    pub workbuddy_cookie: Option<String>,
    /// 所有 Provider 数据根目录的测试重定向
    #[serde(default)]
    pub path_overrides: std::collections::HashMap<String, String>,
}

static CONFIG: OnceLock<Mutex<Config>> = OnceLock::new();

pub fn config() -> std::sync::MutexGuard<'static, Config> {
    let cell = CONFIG.get_or_init(|| Mutex::new(Config::default()));
    cell.lock().unwrap_or_else(|p| p.into_inner())
}

pub fn set_config(patch: Config) {
    let mut c = config();
    *c = patch;
}

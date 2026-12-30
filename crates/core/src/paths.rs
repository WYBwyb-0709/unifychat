//! 各工具数据路径解析（Windows 优先，兼容 mac/linux；Config.path_overrides 可覆盖）
use crate::Config;
use std::path::PathBuf;

#[derive(Debug, Clone, serde::Serialize)]
pub struct Availability {
    pub available: bool,
    pub label: &'static str,
    pub roots: Vec<String>,
    /// Trae 专属：是否检测到加密库 / 旧版库
    #[serde(default)]
    pub encrypted: bool,
    #[serde(default)]
    pub legacy: bool,
}

fn override_or(cfg: &Config, key: &str, default: PathBuf) -> PathBuf {
    cfg.path_overrides.get(key).map(PathBuf::from).unwrap_or(default)
}

/// 测试/CI 环境变量重定向：UNIFY_CODEBUDDY_HOME / UNIFY_DSH_HOME /
/// UNIFY_OPENCODE_HOME / UNIFY_TRAE_ROOTS / UNIFY_TRAE_KEY
fn env_path(key: &str) -> Option<PathBuf> {
    std::env::var(key).ok().filter(|s| !s.is_empty()).map(PathBuf::from)
}

pub fn home() -> PathBuf {
    std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/"))
}

pub fn appdata_dir(name: &str) -> PathBuf {
    match std::env::consts::OS {
        "windows" => {
            let base = std::env::var("APPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(|_| home().join("AppData").join("Roaming"));
            base.join(name)
        }
        "macos" => home().join("Library").join("Application Support").join(name),
        _ => {
            let xdg = std::env::var("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|_| home().join(".config"));
            xdg.join(name)
        }
    }
}

pub fn codebuddy_root(cfg: &Config) -> PathBuf {
    override_or(cfg, "codebuddy",
        env_path("UNIFY_CODEBUDDY_HOME").unwrap_or_else(|| home().join(".codebuddy")))
}

pub fn dsh_root(cfg: &Config) -> PathBuf {
    override_or(cfg, "dsh", {
        env_path("UNIFY_DSH_HOME")
            .or_else(|| std::env::var("DSH_HOME").ok().filter(|s| !s.is_empty()).map(PathBuf::from))
            .unwrap_or_else(|| home().join(".dsh"))
    })
}

pub fn opencode_root(cfg: &Config) -> PathBuf {
    override_or(cfg, "opencode",
        env_path("UNIFY_OPENCODE_HOME").unwrap_or_else(|| home().join(".local").join("share").join("opencode")))
}

/// Trae 产品族根目录：Trae CN / TRAE SOLO CN / Trae（三个都可能存在）
pub fn trae_roots(cfg: &Config) -> Vec<PathBuf> {
    if let Some(v) = cfg.path_overrides.get("trae") {
        return split_roots(v);
    }
    if let Ok(v) = std::env::var("UNIFY_TRAE_ROOTS") {
        if !v.is_empty() {
            return split_roots(&v);
        }
    }
    ["Trae CN", "TRAE SOLO CN", "Trae"].iter().map(|n| appdata_dir(n)).collect()
}

fn split_roots(v: &str) -> Vec<PathBuf> {
    v.split(if cfg!(windows) { ';' } else { ':' }).filter(|s| !s.is_empty()).map(PathBuf::from).collect()
}

/// Trae 解密密钥：设置页配置优先，其次 UNIFY_TRAE_KEY 环境变量
pub fn trae_key_env() -> Option<String> {
    std::env::var("UNIFY_TRAE_KEY").ok().filter(|s| !s.is_empty())
}

pub fn exists(p: &PathBuf) -> bool { p.exists() }

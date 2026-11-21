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
    override_or(cfg, "codebuddy", home().join(".codebuddy"))
}

pub fn dsh_root(cfg: &Config) -> PathBuf {
    override_or(cfg, "dsh", {
        std::env::var("DSH_HOME").map(PathBuf::from).unwrap_or_else(|_| home().join(".dsh"))
    })
}

pub fn opencode_root(cfg: &Config) -> PathBuf {
    override_or(cfg, "opencode", home().join(".local").join("share").join("opencode"))
}

/// Trae 产品族根目录：Trae CN / TRAE SOLO CN / Trae（三个都可能存在）
pub fn trae_roots(cfg: &Config) -> Vec<PathBuf> {
    if let Some(v) = cfg.path_overrides.get("trae") {
        return v.split(if cfg!(windows) { ';' } else { ':' }).filter(|s| !s.is_empty()).map(PathBuf::from).collect();
    }
    ["Trae CN", "TRAE SOLO CN", "Trae"].iter().map(|n| appdata_dir(n)).collect()
}

pub fn exists(p: &PathBuf) -> bool { p.exists() }

//! 云端同步：WorkBuddy 云端工作区 / TRAE SOLO 云端任务
//! 积分不足等中断场景 → 交由用户选择：retry | partial | manual | ignore
use crate::store::{FileRecord, IndexStore};
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Debug, Clone, PartialEq)]
pub enum CloudDetect {
    None,
    Cloud { url: Option<String> },
    Interrupted { url: Option<String> },
}

/// 积分不足/额度耗尽等中断模式（中英文）
pub static CREDIT_PATTERNS: once_shim::LazyPatterns = once_shim::LazyPatterns;

/// 兼容模块：regex 太重，用轻量字符串匹配替代
mod once_shim {
    pub struct LazyPatterns;
    impl LazyPatterns {
        pub fn iter(&self) -> impl Iterator<Item = &'static str> {
            [
                "积分不足",
                "积分已用完",
                "额度不足",
                "余额不足",
                "算力不足",
                "insufficient credit",
                "insufficient balance",
                "insufficient quota",
                "credit exhausted",
                "credits exhausted",
                "used up",
                "quota exceeded",
                "out of credits",
            ]
            .iter()
            .copied()
        }
    }
}

/// 大小写不敏感包含匹配
pub fn contains_ci(hay: &str, needle: &str) -> bool {
    hay.to_lowercase().contains(&needle.to_lowercase())
}

/// 提取正文中第一个云端任务 URL
fn extract_cloud_url(texts: &str) -> Option<String> {
    // 简易 URL 扫描（避免 regex 依赖）
    const HOSTS: [&str; 3] = ["workbuddy.cn", "solo.trae.cn", "trae.cn"];
    let mut urls = Vec::new();
    for token in texts.split(|c: char| c.is_whitespace() || [')', '）', '"', '\'', '>', '<'].contains(&c)) {
        if let Some(idx) = token.find("http") {
            let url = &token[idx..];
            if HOSTS.iter().any(|h| url.contains(h)) {
                urls.push(url.trim_end_matches(|c: char| !c.is_ascii_alphanumeric() && c != '/' && c != '-' && c != '_' && c != '.' && c != '=' && c != '?').to_string());
            }
        }
    }
    urls.first().cloned()
}

/// 深度检测：结合正文判断云端状态与中断
pub fn cloud_deep_detect(messages: &[crate::common::Message], stored_files: &[FileRecord]) -> CloudDetect {
    let texts: String = messages.iter().map(|m| m.text.as_str()).collect::<Vec<_>>().join("\n");
    let limited = &texts[..texts.len().min(200000)];
    let is_workbuddy = contains_ci(limited, "workbuddy.cn")
        || contains_ci(limited, "mcp__") && contains_ci(limited, "library");
    let is_solo = contains_ci(limited, "solo.trae.cn") || contains_ci(limited, "云端任务");
    let url = extract_cloud_url(limited);
    if !is_workbuddy && !is_solo && url.is_none() {
        return CloudDetect::None;
    }
    let interrupted = CREDIT_PATTERNS.iter().any(|p| contains_ci(limited, p));
    let has_artifacts = stored_files.iter().any(|f| f.status == "done");
    if interrupted && !has_artifacts {
        return CloudDetect::Interrupted { url };
    }
    CloudDetect::Cloud { url }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CloudAction {
    Retry,
    Partial,
    Manual,
    Ignore,
}

pub struct CloudSync {
    store: std::sync::Arc<IndexStore>,
    downloads_dir: PathBuf,
    cookie: Option<String>,
    pending: Mutex<std::collections::HashMap<String, Option<String>>>,
}

impl CloudSync {
    pub fn new(store: std::sync::Arc<IndexStore>, downloads_dir: PathBuf, cookie: Option<String>) -> Self {
        CloudSync {
            store,
            downloads_dir,
            cookie,
            pending: Mutex::new(std::collections::HashMap::new()),
        }
    }

    pub fn register_interrupted(&self, session_id: &str, url: Option<String>) {
        self.pending.lock().unwrap().insert(session_id.to_string(), url);
    }

    /// 用户选择处理方式。download 由命令层注入的回调执行（不同来源策略不同）
    pub fn decide(
        &self,
        session_id: &str,
        action: CloudAction,
        downloader: &dyn Fn(&str, Option<&str>, bool) -> Result<(), String>,
    ) -> Result<Option<String>, String> {
        let url = self.pending.lock().unwrap().remove(session_id).flatten();
        let choice_id = format!("choice:{}", session_id);
        match action {
            CloudAction::Retry => {
                if let Some(u) = &url {
                    downloader(session_id, Some(u), false)?;
                }
                self.store.upsert_file(&FileRecord {
                    id: choice_id,
                    session_id: session_id.into(),
                    origin: "choice".into(),
                    remote_path: url.clone().unwrap_or_default(),
                    local_path: String::new(),
                    status: "resolved-retry".into(),
                    size: 0,
                    downloaded_at: now(),
                    error: String::new(),
                })?;
                self.store.set_cloud_status(session_id, "cloud", None)?;
                Ok(None)
            }
            CloudAction::Partial => {
                if let Some(u) = &url {
                    downloader(session_id, Some(u), true)?;
                }
                self.store.upsert_file(&FileRecord {
                    id: choice_id,
                    session_id: session_id.into(),
                    origin: "choice".into(),
                    remote_path: url.clone().unwrap_or_default(),
                    local_path: String::new(),
                    status: "resolved-partial".into(),
                    size: 0,
                    downloaded_at: now(),
                    error: String::new(),
                })?;
                Ok(None)
            }
            CloudAction::Manual => {
                self.store.upsert_file(&FileRecord {
                    id: choice_id,
                    session_id: session_id.into(),
                    origin: "choice".into(),
                    remote_path: url.clone().unwrap_or_default(),
                    local_path: String::new(),
                    status: "resolved-manual".into(),
                    size: 0,
                    downloaded_at: now(),
                    error: String::new(),
                })?;
                Ok(url)
            }
            CloudAction::Ignore => {
                self.store.upsert_file(&FileRecord {
                    id: choice_id,
                    session_id: session_id.into(),
                    origin: "choice".into(),
                    remote_path: String::new(),
                    local_path: String::new(),
                    status: "resolved-ignore".into(),
                    size: 0,
                    downloaded_at: now(),
                    error: String::new(),
                })?;
                self.store.set_cloud_status(session_id, "cloud-ignored", None)?;
                Ok(None)
            }
        }
    }

    /// WorkBuddy 云 URL 下载（带可选 cookie），写入 downloads_dir/workbuddy/<session>/
    pub fn download_workbuddy_urls(&self, session_id: &str, messages: &[crate::common::Message]) -> Result<Vec<String>, String> {
        let texts: String = messages.iter().map(|m| m.text.as_str()).collect::<Vec<_>>().join("\n");
        let dir = self.downloads_dir.join("workbuddy").join(session_id.replace([':', '\\', '/'], "_"));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let mut results = Vec::new();
        for url in collect_urls(&texts, "workbuddy.cn") {
            let id = format!("wb:{}:{}", session_id, url.len());
            let name = url.split('/').next_back().unwrap_or("file").split('?').next().unwrap_or("file").to_string();
            let local = dir.join(if name.is_empty() { "file".into() } else { name });
            let mut req = ureq::get(&url);
            if let Some(c) = &self.cookie {
                req = req.set("Cookie", c);
            }
            match req.timeout(std::time::Duration::from_secs(20)).call() {
                Ok(resp) => {
                    let mut buf = Vec::new();
                    use std::io::Read;
                    let _ = resp.into_reader().take(64 * 1024 * 1024).read_to_end(&mut buf);
                    match std::fs::write(&local, &buf) {
                        Ok(_) => {
                            self.store
                                .upsert_file(&FileRecord {
                                    id,
                                    session_id: session_id.into(),
                                    origin: "workbuddy-cloud".into(),
                                    remote_path: url.clone(),
                                    local_path: local.display().to_string(),
                                    status: "done".into(),
                                    size: buf.len() as i64,
                                    downloaded_at: now(),
                                    error: String::new(),
                                })
                                .ok();
                            results.push(local.display().to_string());
                        }
                        Err(e) => self.record_failure(id, session_id, url, &e.to_string()),
                    }
                }
                Err(e) => self.record_failure(id, session_id, url, &e.to_string()),
            }
        }
        Ok(results)
    }

    fn record_failure(&self, id: String, session_id: &str, url: String, err: &str) {
        self.store
            .upsert_file(&FileRecord {
                id,
                session_id: session_id.into(),
                origin: "workbuddy-cloud".into(),
                remote_path: url,
                local_path: String::new(),
                status: "failed".into(),
                size: 0,
                downloaded_at: now(),
                error: err.to_string(),
            })
            .ok();
    }

    /// TRAE SOLO：无公开 API → 返回任务页 URL 引导手动导出
    pub fn solo_manual_url(&self, messages: &[crate::common::Message]) -> String {
        let texts: String = messages.iter().map(|m| m.text.as_str()).collect::<Vec<_>>().join("\n");
        collect_urls(&texts, "solo.trae.cn").first().cloned().unwrap_or_else(|| "https://solo.trae.cn".into())
    }
}

fn collect_urls(texts: &str, host: &str) -> Vec<String> {
    let mut out = Vec::new();
    for token in texts.split(|c: char| c.is_whitespace() || [')', '）', '"', '\'', '>', '<', ','].contains(&c)) {
        if let Some(idx) = token.find("http") {
            let url = &token[idx..];
            if url.contains(host) {
                let trimmed = url.trim_end_matches(|c: char| !c.is_ascii_alphanumeric() && c != '/' && c != '-' && c != '_' && c != '.' && c != '=' && c != '?');
                if !trimmed.is_empty() && !out.contains(&trimmed.to_string()) {
                    out.push(trimmed.to_string());
                }
            }
        }
    }
    out
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::{Message, Role};

    fn msg(text: &str) -> Message {
        Message { seq: 0, role: Role::User, ts: None, text: text.into(), blocks: vec![] }
    }

    #[test]
    fn detect_interrupted() {
        let msgs = vec![msg("帮我生成报表文件 https://solo.trae.cn/task/123"), msg("任务执行中…抱歉，积分不足，任务已中断。")];
        assert!(matches!(cloud_deep_detect(&msgs, &[]), CloudDetect::Interrupted { .. }));
    }

    #[test]
    fn detect_with_artifacts_is_cloud() {
        let msgs = vec![msg("任务在 solo.trae.cn/task/1"), msg("积分不足，已中断。")];
        let files = vec![FileRecord {
            id: "f".into(),
            session_id: "s".into(),
            origin: "wb".into(),
            remote_path: String::new(),
            local_path: "/x".into(),
            status: "done".into(),
            size: 0,
            downloaded_at: 0,
            error: String::new(),
        }];
        assert!(matches!(cloud_deep_detect(&msgs, &files), CloudDetect::Cloud { .. }));
    }

    #[test]
    fn detect_normal_cloud() {
        let msgs = vec![msg("任务在 solo.trae.cn/task/1"), msg("完成，产物已生成。")];
        assert!(matches!(cloud_deep_detect(&msgs, &[]), CloudDetect::Cloud { .. }));
    }

    #[test]
    fn detect_none() {
        let msgs = vec![msg("本地重构代码")];
        assert_eq!(cloud_deep_detect(&msgs, &[]), CloudDetect::None);
    }
}

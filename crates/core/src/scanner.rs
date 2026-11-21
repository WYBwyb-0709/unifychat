//! 增量扫描调度：聚合所有 Provider 会话 → 索引库（后台线程轮询）
use crate::cloud::{cloud_deep_detect, CREDIT_PATTERNS};
use crate::providers::{Provider, SessionMeta};
use crate::store::{FileRecord, IndexStore};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub struct Scanner {
    providers: Vec<Box<dyn Provider>>,
}

impl Scanner {
    pub fn new(providers: Vec<Box<dyn Provider>>) -> Self {
        Scanner { providers }
    }

    /// 扫描一次，返回变更的会话数
    pub fn scan_once(&self, store: &Arc<IndexStore>) -> usize {
        let mut changed = 0usize;
        for p in &self.providers {
            let sessions = p.list_sessions();
            for s in sessions {
                // 先取旧记录（用于增量判断），再更新
                let prev = store.get_session(&s.id);
                let need_body = match &prev {
                    None => s.message_count > 0 && s.message_count <= 500,
                    Some(prev) => prev.updated_at != s.updated_at && s.message_count > 0 && s.message_count <= 500,
                };
                // 云端检测：元数据级 + 正文级
                let meta_cloud = meta_level_detect(&s);
                if meta_cloud.0 {
                    let msgs = if need_body { p.read_session(&s.native_id) } else { vec![] };
                    let files = store.list_files(Some(&s.id)).unwrap_or_default();
                    let det = cloud_deep_detect(&msgs, &files);
                    let (status, url): (String, Option<String>) = match det {
                        crate::cloud::CloudDetect::None => ("cloud".to_string(), None),
                        crate::cloud::CloudDetect::Cloud { url } => ("cloud".to_string(), url),
                        crate::cloud::CloudDetect::Interrupted { url } => {
                            // 中断 → 记录待选择项，UI 渲染选择卡片
                            store
                                .upsert_file(&FileRecord {
                                    id: format!("choice:{}", s.id),
                                    session_id: s.id.clone(),
                                    origin: "choice".into(),
                                    remote_path: url.clone().unwrap_or_default(),
                                    local_path: String::new(),
                                    status: "need-choice".into(),
                                    size: 0,
                                    downloaded_at: now_ms(),
                                    error: "云端任务疑似因积分不足中断，产物可能未生成，请选择处理方式".into(),
                                })
                                .ok();
                            ("interrupted".to_string(), url)
                        }
                    };
                    let _ = store.upsert_session(&s, &status, url.as_deref().unwrap_or(""));
                } else {
                    let _ = store.upsert_session(&s, meta_cloud.1, &meta_cloud.2);
                }
                // 正文增量：新会话或更新时间变化才重读
                if need_body {
                    let msgs = p.read_session(&s.native_id);
                    if !msgs.is_empty() {
                        let _ = store.replace_messages(&s.id, &msgs);
                        changed += 1;
                    }
                }
            }
        }
        changed
    }

    /// 后台轮询线程
    pub fn start(self: Arc<Self>, store: Arc<IndexStore>, interval_ms: u64, stop: Arc<AtomicBool>) {
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let _ = self.scan_once(&store);
                std::thread::sleep(Duration::from_millis(interval_ms));
            }
        });
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 元数据级云端识别：标题/项目路径含云端 URL
fn meta_level_detect(s: &SessionMeta) -> (bool, &'static str, String) {
    let hay = format!("{} {}", s.title, s.project_path);
    if hay.contains("workbuddy.cn") || hay.contains("solo.trae.cn") {
        return (true, "cloud", String::new());
    }
    (false, "none", String::new())
}

/// 兼容引用（防止 CREDIT_PATTERNS 未使用告警）
#[allow(dead_code)]
fn _touch() -> bool {
    CREDIT_PATTERNS.iter().any(|p| crate::cloud::contains_ci("积分不足", p))
}

/// 供 Tauri 命令使用：按 id 重新读取会话正文
pub fn read_messages_for(store: &IndexStore, providers: &[Box<dyn Provider>], session_id: &str) -> Vec<crate::common::Message> {
    let Some(s) = store.get_session(session_id) else { return vec![] };
    if let Some(p) = providers.iter().find(|p| p.id() == s.provider) {
        return p.read_session(&s.native_id);
    }
    vec![]
}

/// 会话正文缓存（避免 Tauri 命令重复读盘）——简单 LRU 略，直接实时读取
#[allow(dead_code)]
pub type BodyCache = HashMap<String, Vec<crate::common::Message>>;

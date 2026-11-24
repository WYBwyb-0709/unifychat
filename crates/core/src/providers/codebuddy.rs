//! CodeBuddy / WorkBuddy 适配器：~/.codebuddy/projects/<URL编码项目路径>/<sessionId>.jsonl
use super::{LaunchSpec, Provider, SessionMeta, CODEBUDDY};
use crate::common::{normalize_line, title_from, Message};
use crate::paths;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::Path;

pub struct CodeBuddyProvider;

fn cmd() -> String {
    crate::config().cmd_codebuddy.clone().unwrap_or_else(|| "codebuddy".into())
}

impl Provider for CodeBuddyProvider {
    fn id(&self) -> &'static str { CODEBUDDY }
    fn label(&self) -> &'static str { "CodeBuddy / WorkBuddy" }

    fn detect(&self) -> paths::Availability {
        let root = paths::codebuddy_root(&crate::config());
        paths::Availability {
            available: root.exists(),
            label: self.label(),
            roots: vec![root.display().to_string()],
            encrypted: false,
            legacy: false,
        }
    }

    fn list_sessions(&self) -> Vec<SessionMeta> {
        let root = paths::codebuddy_root(&crate::config());
        let proj_root = root.join("projects");
        let mut out = Vec::new();
        if !proj_root.exists() {
            return out;
        }
        for dir in fs::read_dir(&proj_root).into_iter().flatten().flatten() {
            let dir = dir.path();
            if !dir.is_dir() {
                continue;
            }
            let project_path = url_decode(&dir.file_name().unwrap_or_default().to_string_lossy());
            for f in fs::read_dir(&dir).into_iter().flatten().flatten() {
                let fp = f.path();
                if fp.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                    continue;
                }
                let native_id = fp.file_stem().unwrap_or_default().to_string_lossy().to_string();
                let meta = read_meta(&fp);
                let Some(meta) = meta else { continue };
                let (project_kind, project_name) = match meta.4 {
                    Some(ref pn) if !pn.is_empty() => {
                        (crate::providers::PROJECT_ORG, Some(pn.clone()))
                    }
                    _ => (crate::providers::PROJECT_WORKSPACE, None),
                };
                out.push(SessionMeta {
                    id: format!("{}:{}", CODEBUDDY, native_id),
                    provider: CODEBUDDY,
                    native_id,
                    project_path: project_path.clone(),
                    project_kind,
                    project_name,
                    title: meta.0,
                    started_at: meta.1,
                    updated_at: meta.2,
                    message_count: meta.3,
                    source: "local",
                });
            }
        }
        out
    }

    fn read_session(&self, native_id: &str) -> Vec<Message> {
        let root = paths::codebuddy_root(&crate::config());
        let proj_root = root.join("projects");
        if !proj_root.exists() {
            return vec![];
        }
        for dir in fs::read_dir(&proj_root).into_iter().flatten().flatten() {
            let fp = dir.path().join(format!("{}.jsonl", native_id));
            if fp.exists() {
                return parse_jsonl(&fp);
            }
        }
        vec![]
    }

    fn resume_spec(&self, meta: &SessionMeta) -> Option<LaunchSpec> {
        Some(LaunchSpec {
            exe: cmd(),
            args: vec!["--resume".into(), meta.native_id.clone()],
            cwd: Some(meta.project_path.clone()).filter(|s| !s.is_empty()),
            needs_terminal: true,
            gui_only: false,
            session_title: None,
            stdin: None,
        })
    }

    fn inject_spec(&self, bundle: &str, task: &str, _meta: Option<&SessionMeta>) -> Option<LaunchSpec> {
        Some(LaunchSpec {
            exe: cmd(),
            args: vec!["-p".into()],
            cwd: None,
            needs_terminal: true,
            gui_only: false,
            session_title: None,
            stdin: None,
        }
        .with_stdin(bundle, task))
    }
}

/// 轻量元数据读取（只取前若干行）
fn read_meta(fp: &Path) -> Option<(String, Option<i64>, Option<i64>, usize, Option<String>)> {
    let file = fs::File::open(fp).ok()?;
    let mut title = None;
    let mut started = None;
    let mut updated = None;
    let mut count = 0usize;
    // WorkBuddy 生态：会话行可携带协作项目名（项目→任务两层结构）
    let mut project_name = None;
    for line in BufReader::new(file).lines().map_while(Result::ok) {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
        if project_name.is_none() {
            for key in ["projectName", "project", "project_name"] {
                if let Some(pn) = v.get(key).and_then(|x| x.as_str()) {
                    if !pn.is_empty() {
                        project_name = Some(pn.to_string());
                        break;
                    }
                }
            }
        }
        if v.get("type").and_then(|t| t.as_str()) == Some("summary") {
            if title.is_none() {
                title = v.get("summary").and_then(|s| s.as_str()).map(String::from);
            }
            continue;
        }
        if let Some(n) = normalize_line(&v) {
            count += 1;
            if started.is_none() {
                started = n.ts;
            }
            if n.ts.is_some() {
                updated = n.ts;
            }
            if title.is_none() && n.role == crate::common::Role::User && !n.text.is_empty() {
                title = Some(title_from(&n.text, 60));
            }
        }
    }
    Some((
        title.unwrap_or_else(|| "（无标题）".into()),
        started,
        updated,
        count,
        project_name,
    ))
}

pub(crate) fn parse_jsonl(fp: &Path) -> Vec<Message> {
    let file = match fs::File::open(fp) {
        Ok(f) => f,
        Err(_) => return vec![],
    };
    let mut messages = Vec::new();
    for line in BufReader::new(file).lines().map_while(Result::ok) {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
        if v.get("type").and_then(|t| t.as_str()) == Some("summary") {
            continue;
        }
        if let Some(n) = normalize_line(&v) {
            messages.push(Message {
                seq: messages.len(),
                role: n.role,
                ts: n.ts,
                text: n.text,
                blocks: n.blocks,
            });
        }
    }
    messages
}

/// URL 解码（项目目录名）
pub(crate) fn url_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (
                (b[i + 1] as char).to_digit(16),
                (b[i + 2] as char).to_digit(16),
            ) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

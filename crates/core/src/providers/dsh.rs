//! DeepSeek Harness (DSH) 适配器
//!   新版 (v0.2+, 实测 0.2.2-rc.1)：~/.dsh/sessions/<cwd-slug>/session-<uuid>/session.v4.jsonl.zstd
//!     - zstd 压缩 JSONL，事件流：session / user/message / assistant/message / session/title ...
//!   旧版兼容：~/.dsh/sessions/*.jsonl（未压缩）
use super::{LaunchSpec, Provider, SessionMeta, DSH};
use crate::common::{normalize_line, title_from, Message};
use crate::paths;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

pub struct DshProvider;

fn cmd() -> String {
    crate::config().cmd_dsh.clone().unwrap_or_else(|| "dsh".into())
}

impl Provider for DshProvider {
    fn id(&self) -> &'static str { DSH }
    fn label(&self) -> &'static str { "DeepSeek Harness" }

    fn detect(&self) -> paths::Availability {
        let root = paths::dsh_root(&crate::config());
        paths::Availability {
            available: root.join("sessions").exists() || root.exists(),
            label: self.label(),
            roots: vec![root.display().to_string()],
            encrypted: false,
            legacy: false,
        }
    }

    fn list_sessions(&self) -> Vec<SessionMeta> {
        let dir = paths::dsh_root(&crate::config()).join("sessions");
        let mut out = Vec::new();
        if !dir.exists() {
            return out;
        }
        // 新版：sessions/<slug>/session-<uuid>/session.v4.jsonl.zstd
        for slug in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let slug_path = slug.path();
            if !slug_path.is_dir() {
                continue;
            }
            for sd in fs::read_dir(&slug_path).into_iter().flatten().flatten() {
                let sess_dir = sd.path();
                if !sess_dir.is_dir() {
                    continue;
                }
                let zst = sess_dir.join("session.v4.jsonl.zstd");
                let plain = sess_dir.join("session.v4.jsonl");
                let fp = if zst.exists() { zst } else if plain.exists() { plain } else { continue };
                let Some(meta) = read_meta_v4(&fp) else { continue };
                let native_id = sess_dir
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();
                out.push(SessionMeta {
                    id: format!("{}:{}", DSH, native_id),
                    provider: DSH,
                    native_id,
                    project_path: meta.0,
                    project_kind: crate::providers::PROJECT_WORKSPACE,
                    project_name: None,
                    title: meta.1,
                    started_at: meta.2,
                    updated_at: meta.3,
                    message_count: meta.4,
                    source: "local",
                });
            }
        }
        // 旧版：sessions/*.jsonl
        for f in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let fp = f.path();
            if fp.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                continue;
            }
            let native_id = fp.file_stem().unwrap_or_default().to_string_lossy().to_string();
            let Some(meta) = read_meta_v4(&fp) else { continue };
            out.push(SessionMeta {
                id: format!("{}:{}", DSH, native_id),
                provider: DSH,
                native_id,
                project_path: meta.0,
                project_kind: crate::providers::PROJECT_WORKSPACE,
                project_name: None,
                title: meta.1,
                started_at: meta.2,
                updated_at: meta.3,
                message_count: meta.4,
                source: "local",
            });
        }
        out
    }

    fn read_session(&self, native_id: &str) -> Vec<Message> {
        let sessions = paths::dsh_root(&crate::config()).join("sessions");
        // 新版：按目录名定位（session-<uuid>），也接受裸 uuid
        for slug in fs::read_dir(&sessions).into_iter().flatten().flatten() {
            let sp = slug.path();
            if !sp.is_dir() {
                continue;
            }
            for sd in fs::read_dir(&sp).into_iter().flatten().flatten() {
                let name = sd.file_name().to_string_lossy().to_string();
                if name == native_id || name == format!("session-{}", native_id) {
                    let zst = sd.path().join("session.v4.jsonl.zstd");
                    let plain = sd.path().join("session.v4.jsonl");
                    let fp = if zst.exists() { zst } else if plain.exists() { plain } else { continue };
                    return parse_events(&fp);
                }
            }
        }
        // 旧版扁平 jsonl
        let fp = sessions.join(format!("{}.jsonl", native_id));
        if fp.exists() {
            return parse_events(&fp);
        }
        vec![]
    }

    fn resume_spec(&self, meta: &SessionMeta) -> Option<LaunchSpec> {
        Some(LaunchSpec {
            exe: cmd(),
            // 实测：dsh headless --session-id session-… "continue"
            args: vec!["headless".into(), "--session-id".into(), meta.native_id.clone(), "继续这个会话".into()],
            cwd: Some(meta.project_path.clone()).filter(|s| !s.is_empty()),
            needs_terminal: true,
            gui_only: false,
            session_title: None,
            stdin: None,
        })
    }

    fn inject_spec(&self, bundle: &str, task: &str, meta: Option<&SessionMeta>) -> Option<LaunchSpec> {
        let mut args = vec!["headless".into()];
        if let Some(m) = meta {
            args.extend(["--session-id".into(), m.native_id.clone()]);
        }
        args.push("--task".into());
        Some(LaunchSpec {
            exe: cmd(),
            args,
            cwd: None,
            needs_terminal: true,
            gui_only: false,
            session_title: None,
            stdin: None,
        }
        .with_stdin(bundle, task))
    }
}

fn open_lines(fp: &Path) -> Option<BufReader<Box<dyn std::io::Read + Send>>> {
    let file = fs::File::open(fp).ok()?;
    if fp.extension().and_then(|e| e.to_str()) == Some("zstd") {
        let dec = zstd::stream::Decoder::new(file).ok()?;
        Some(BufReader::new(Box::new(dec)))
    } else {
        Some(BufReader::new(Box::new(file)))
    }
}

/// 收集 v4 事件流中的元数据与消息
fn read_meta_v4(fp: &Path) -> Option<(String, String, Option<i64>, Option<i64>, usize)> {
    let reader = open_lines(fp)?;
    let (mut cwd, mut title, mut count) = (String::new(), None, 0usize);
    let (mut started, mut updated) = (None, None);
    for line in reader.lines().map_while(Result::ok) {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
        match v.get("type").and_then(|t| t.as_str()) {
            Some("session") => {
                cwd = v.get("cwd").and_then(|c| c.as_str()).unwrap_or("").to_string();
                started = v.get("createdAt").and_then(|t| t.as_i64());
            }
            // 旧版扁平格式：prompt / response / tool
            Some("prompt") | Some("response") | Some("tool") => {
                if v.get("type").and_then(|t| t.as_str()) == Some("prompt") {
                    if let Some(c) = v.get("cwd").and_then(|c| c.as_str()) {
                        cwd = c.to_string();
                    }
                }
                count += 1;
                if title.is_none() {
                    if let Some(text) = v.get("text").and_then(|t| t.as_str()) {
                        if !text.trim().is_empty() {
                            title = Some(title_from(text, 60));
                        }
                    }
                }
            }
            Some("user/message") | Some("assistant/message") => {
                let d = v.get("data")?;
                // 只统计真实对话：用户消息排除 runtime context 快照
                if v.get("type").and_then(|t| t.as_str()) == Some("user/message") {
                    let kind = d.get("source").and_then(|s| s.get("kind")).and_then(|k| k.as_str()).unwrap_or("user");
                    if kind != "user" {
                        continue;
                    }
                }
                count += 1;
                let ts = v.get("time").and_then(|t| t.as_i64());
                if updated.is_none() {
                    updated = ts;
                }
                if let Some(t) = ts {
                    updated = Some(t);
                }
                if title.is_none() {
                    if let Some(text) = first_text(d.get("content")) {
                        if !text.trim().is_empty() {
                            title = Some(title_from(&text, 60));
                        }
                    }
                }
            }
            Some("session/title") => {
                // LLM 生成的标题优先
                if let Some(t) = v.get("data").and_then(|d| d.get("title")).and_then(|t| t.as_str()) {
                    if !t.trim().is_empty() {
                        title = Some(t.to_string());
                    }
                }
            }
            _ => {}
        }
    }
    Some((cwd, title.unwrap_or_else(|| "（无标题）".into()), started, updated, count))
}

fn first_text(content: Option<&serde_json::Value>) -> Option<String> {
    let c = content?;
    if let Some(arr) = c.as_array() {
        for item in arr {
            if item.get("type").and_then(|t| t.as_str()) == Some("text") {
                if let Some(t) = item.get("text").and_then(|t| t.as_str()) {
                    return Some(t.to_string());
                }
            }
        }
    }
    None
}

/// 解析 v4 事件流为消息时间线
pub(crate) fn parse_events(fp: &Path) -> Vec<Message> {
    let Some(reader) = open_lines(fp) else { return vec![] };
    let mut messages = Vec::new();
    for line in reader.lines().map_while(Result::ok) {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
        let typ = v.get("type").and_then(|t| t.as_str()).unwrap_or("");
        // 旧版扁平格式：prompt / response / tool
        if matches!(typ, "prompt" | "response" | "tool") {
            let text = v.get("text").and_then(|t| t.as_str()).unwrap_or("").trim().to_string();
            if text.is_empty() {
                continue;
            }
            let role = match typ {
                "prompt" => crate::common::Role::User,
                "response" => crate::common::Role::Assistant,
                _ => match v.get("role").and_then(|r| r.as_str()) {
                    Some("user") => crate::common::Role::User,
                    Some("assistant") => crate::common::Role::Assistant,
                    Some("system") => crate::common::Role::System,
                    _ => crate::common::Role::Tool,
                },
            };
            messages.push(Message { seq: messages.len(), role, ts: None, text, blocks: vec![] });
            continue;
        }
        if typ != "user/message" && typ != "assistant/message" {
            continue;
        }
        let d = v.get("data").cloned().unwrap_or(serde_json::Value::Null);
        if typ == "user/message" {
            let kind = d.get("source").and_then(|s| s.get("kind")).and_then(|k| k.as_str()).unwrap_or("user");
            if kind != "user" {
                continue; // 跳过 runtime context 快照
            }
        }
        let ts = v.get("time").and_then(|t| t.as_i64());
        let role = d.get("role").and_then(|r| r.as_str()).unwrap_or(if typ == "user/message" { "user" } else { "assistant" });
        let mut blocks_json: Vec<serde_json::Value> = Vec::new();
        if let Some(arr) = d.get("content").and_then(|c| c.as_array()) {
            for item in arr {
                match item.get("type").and_then(|t| t.as_str()) {
                    Some("text") | Some("tool_use") | Some("tool") => blocks_json.push(item.clone()),
                    _ => {}
                }
            }
        }
        if blocks_json.is_empty() {
            continue;
        }
        // 借用 normalize_line 完成统一规范化
        let line = serde_json::json!({
            "role": role,
            "message": {"role": role, "content": blocks_json},
            "time": ts,
        });
        if let Some(n) = normalize_line(&line) {
            if !n.text.trim().is_empty() {
                messages.push(Message { seq: messages.len(), role: n.role, ts: if ts.is_some() { ts } else { n.ts }, text: n.text, blocks: n.blocks });
            }
        }
    }
    messages
}

/// 兼容旧接口：扁平 jsonl 也走事件解析
pub(crate) fn parse_jsonl(fp: &Path) -> Vec<Message> {
    parse_events(fp)
}

/// 定位会话文件（供测试与调试）
pub(crate) fn find_session_file(root: &Path, native_id: &str) -> Option<PathBuf> {
    let sessions = root.join("sessions");
    for slug in fs::read_dir(&sessions).into_iter().flatten().flatten() {
        let sp = slug.path();
        if !sp.is_dir() {
            continue;
        }
        for sd in fs::read_dir(&sp).into_iter().flatten().flatten() {
            let name = sd.file_name().to_string_lossy().to_string();
            if name == native_id || name == format!("session-{}", native_id) {
                let zst = sd.path().join("session.v4.jsonl.zstd");
                let plain = sd.path().join("session.v4.jsonl");
                return Some(if zst.exists() { zst } else { plain });
            }
        }
    }
    None
}

//! OpenCode 适配器：
//!   新版 ~/.local/share/opencode/opencode.db（SQLite，列名嗅探防御式读取）
//!   旧版 project/<路径>/storage/session/{session/*.json, message/*.json}
use super::{LaunchSpec, Provider, SessionMeta, OPENCODE};
use crate::common::{chrono_like_parse, normalize_line, Message};
use crate::paths;
use rusqlite::Connection;
use std::fs;
use std::path::Path;

pub struct OpenCodeProvider;

fn cmd() -> String {
    crate::config().cmd_opencode.clone().unwrap_or_else(|| "opencode".into())
}

impl Provider for OpenCodeProvider {
    fn id(&self) -> &'static str { OPENCODE }
    fn label(&self) -> &'static str { "OpenCode" }

    fn detect(&self) -> paths::Availability {
        let root = paths::opencode_root(&crate::config());
        paths::Availability {
            available: root.exists(),
            label: self.label(),
            roots: vec![root.display().to_string()],
            encrypted: false,
            legacy: false,
        }
    }

    fn list_sessions(&self) -> Vec<SessionMeta> {
        let root = paths::opencode_root(&crate::config());
        if !root.exists() {
            return vec![];
        }
        let db = root.join("opencode.db");
        if db.exists() {
            let out = list_from_db(&db);
            if !out.is_empty() {
                return out;
            }
        }
        list_legacy(&root)
    }

    fn read_session(&self, native_id: &str) -> Vec<Message> {
        let root = paths::opencode_root(&crate::config());
        let db = root.join("opencode.db");
        if db.exists() {
            if let Ok(conn) = Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY) {
                let msgs = read_from_db(&conn, native_id);
                if !msgs.is_empty() {
                    return msgs;
                }
            }
        }
        read_legacy(&root, native_id)
    }

    fn resume_spec(&self, meta: &SessionMeta) -> Option<LaunchSpec> {
        Some(LaunchSpec {
            exe: cmd(),
            args: vec!["--session".into(), meta.native_id.clone()],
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
            args: vec!["run".into()],
            cwd: None,
            needs_terminal: true,
            gui_only: false,
            session_title: None,
            stdin: None,
        }
        .with_stdin(bundle, task))
    }
}

// ---- 列名嗅探工具 ----
fn list_tables(conn: &Connection) -> Vec<String> {
    conn.prepare("SELECT name FROM sqlite_master WHERE type='table'")
        .and_then(|mut st| st.query_map([], |r| r.get::<_, String>(0)).map(|rows| rows.filter_map(Result::ok).collect()))
        .unwrap_or_default()
}

fn cols(conn: &Connection, table: &str) -> Vec<String> {
    conn.prepare(&format!("PRAGMA table_info(\"{}\")", table))
        .and_then(|mut st| st.query_map([], |r| r.get::<_, String>(1)).map(|rows| rows.filter_map(Result::ok).collect()))
        .unwrap_or_default()
}

fn pick<'a>(candidates: &[&str], names: &'a [String]) -> Option<&'a String> {
    for c in candidates {
        if let Some(n) = names.iter().find(|n| n.eq_ignore_ascii_case(c)) {
            return Some(n);
        }
    }
    None
}

fn is_uuid_like(s: &str) -> bool {
    let n = s.len();
    n >= 8 && n <= 64 && s.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

fn ts_to_ms(v: Option<rusqlite::types::Value>) -> Option<i64> {
    use rusqlite::types::Value as V;
    match v? {
        V::Integer(n) => Some(if n > 1_000_000_000_000 { n } else { n * 1000 }),
        V::Real(n) => Some((n * 1000.0) as i64),
        V::Text(s) => chrono_like_parse(&s).or_else(|_| s.parse::<i64>()).ok(),
        _ => None,
    }
}

/// 新版 SQLite：防御式列名嗅探
pub(crate) fn list_from_db(db: &Path) -> Vec<SessionMeta> {
    let mut out = Vec::new();
    let Ok(conn) = Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY) else { return out };
    let tables = list_tables(&conn);
    // 精确优先：真实库有 session / session_context_epoch / session_message 等多表
    let sess_table = tables
        .iter()
        .find(|t| t.eq_ignore_ascii_case("session"))
        .or_else(|| tables.iter().find(|t| t.to_lowercase().contains("session") && !t.to_lowercase().contains("message")));
    let Some(sess_table) = sess_table else { return out };

    let names = cols(&conn, sess_table);
    let Some(c_id) = pick(&["id", "session_id", "sessionid"], &names).cloned() else { return out };
    let c_title = pick(&["title", "name", "summary"], &names).cloned();
    let c_dir = pick(&["directory", "project", "path"], &names).cloned();
    let c_created = pick(&["time_created", "timecreated", "created_at", "createdat", "created"], &names).cloned();
    let c_updated = pick(&["time_updated", "timeupdated", "updated_at", "updatedat", "updated"], &names).cloned();

    // 消息计数（精确 message 表优先）
    let mut counts: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
    if let Some(msg_table) = tables
        .iter()
        .find(|t| t.eq_ignore_ascii_case("message"))
        .or_else(|| tables.iter().find(|t| t.to_lowercase().contains("message")))
    {
        let mnames = cols(&conn, msg_table);
        if let Some(c_sess) = pick(&["session_id", "sessionid", "session"], &mnames) {
            let sql = format!("SELECT \"{c}\", COUNT(*) FROM \"{t}\" GROUP BY \"{c}\"", c = c_sess, t = msg_table);
            if let Ok(mut st) = conn.prepare(&sql) {
                if let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))) {
                    for (sid, n) in rows.flatten() {
                        counts.insert(sid, n);
                    }
                }
            }
        }
    }

    // 构建 SELECT（缺失列用 NULL 占位）
    let sel = |c: &Option<String>, fallback: &str| c.clone().unwrap_or_else(|| format!("NULL AS \"{}\"", fallback));
    let sql = format!(
        "SELECT {id}, {title}, {dir}, {created}, {updated} FROM \"{t}\"",
        id = sel(&Some(c_id.clone()), "id"),
        title = sel(&c_title, "title"),
        dir = sel(&c_dir, "dir"),
        created = sel(&c_created, "created"),
        updated = sel(&c_updated, "updated"),
        t = sess_table
    );
    let Ok(mut st) = conn.prepare(&sql) else { return out };
    let rows = st.query_map([], |r| {
        Ok((
            r.get::<_, Option<String>>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, Option<rusqlite::types::Value>>(3)?,
            r.get::<_, Option<rusqlite::types::Value>>(4)?,
        ))
    });
    for row in rows.into_iter().flatten().flatten() {
        let (native_id, title, dir, created, updated) = row;
        let Some(native_id) = native_id else { continue };
        let dir = dir.filter(|d| !is_uuid_like(d)).unwrap_or_default();
        let started = ts_to_ms(created);
        let updated = ts_to_ms(updated).or(started);
        out.push(SessionMeta {
            id: format!("{}:{}", OPENCODE, native_id),
            provider: OPENCODE,
            message_count: counts.get(&native_id).copied().unwrap_or(0) as usize,
            native_id,
            project_path: dir,
            project_kind: crate::providers::PROJECT_WORKSPACE,
            project_name: None,
            title: title.filter(|t| !t.is_empty()).unwrap_or_else(|| "（无标题）".into()),
            started_at: started,
            updated_at: updated,
            source: "local",
        });
    }
    out
}

fn json_to_content(v: rusqlite::types::Value) -> Option<serde_json::Value> {
    use rusqlite::types::Value as V;
    match v {
        V::Text(s) => serde_json::from_str(&s).ok(),
        V::Blob(b) => serde_json::from_slice(&b).ok(),
        V::Null => None,
        V::Integer(n) => serde_json::to_value(n).ok(),
        V::Real(n) => serde_json::to_value(n).ok(),
    }
}

fn read_from_db(conn: &Connection, native_id: &str) -> Vec<Message> {
    let mut messages = Vec::new();
    let tables = list_tables(conn);
    let msg_table = tables
        .iter()
        .find(|t| t.eq_ignore_ascii_case("message"))
        .or_else(|| tables.iter().find(|t| t.to_lowercase().contains("message")));
    let Some(msg_table) = msg_table else { return messages };
    let names = cols(conn, msg_table);
    let c_sess = pick(&["session_id", "sessionid", "session"], &names).cloned();
    let c_data = pick(&["data", "payload", "content"], &names).cloned();
    let Some(c_data) = c_data else { return messages };
    let c_mid = pick(&["id", "message_id", "messageid"], &names).cloned();
    let c_time = pick(&["time_created", "timecreated", "created_at"], &names).cloned();

    let mut sql = format!("SELECT \"{c}\"", c = c_data);
    if c_mid.is_some() {
        sql.push_str(&format!(", \"{m}\"", m = c_mid.clone().unwrap()));
    }
    sql.push_str(&format!(" FROM \"{t}\"", t = msg_table));
    if let Some(c) = &c_sess {
        sql.push_str(&format!(" WHERE \"{c}\" = ?1"));
    }
    if c_time.is_some() {
        sql.push_str(&format!(" ORDER BY \"{c}\"", c = c_time.clone().unwrap()));
    }
    let Ok(mut st) = conn.prepare(&sql) else { return messages };
    let binder: Vec<String> = if c_sess.is_some() { vec![native_id.to_string()] } else { vec![] };
    let rows = st.query_map(rusqlite::params_from_iter(binder.iter()), |r| {
        Ok((
            r.get::<_, rusqlite::types::Value>(0)?,
            if c_mid.is_some() { r.get::<_, Option<String>>(1)? } else { None },
        ))
    });

    // part 表：正文实际存放位置（opencode >=1.0）
    let part_rows: Vec<(String, rusqlite::types::Value)> = tables
        .iter()
        .find(|t| t.eq_ignore_ascii_case("part"))
        .and_then(|pt| {
            let pnames = cols(conn, pt);
            let p_mid = pick(&["message_id", "messageid"], &pnames)?;
            let p_data = pick(&["data", "payload", "content"], &pnames)?;
            let p_time = pick(&["time_created", "timecreated"], &pnames).cloned();
            let mut sql = format!("SELECT \"{m}\", \"{d}\" FROM \"{t}\"", m = p_mid, d = p_data, t = pt);
            if let Some(c) = &c_sess {
                sql.push_str(&format!(" WHERE \"{c}\" = ?1"));
            }
            if let Some(t) = &p_time {
                sql.push_str(&format!(" ORDER BY \"{t}\""));
            }
            let Ok(mut st) = conn.prepare(&sql) else { return None };
            let binder: Vec<String> = if c_sess.is_some() { vec![native_id.to_string()] } else { vec![] };
            let rows: Result<Vec<_>, _> = st
                .query_map(rusqlite::params_from_iter(binder.iter()), |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, rusqlite::types::Value>(1)?))
                })
                .map(|it| it.filter_map(Result::ok).collect());
            rows.ok()
        })
        .unwrap_or_default();

    for row in rows.into_iter().flatten().flatten() {
        let (meta_v, mid) = row;
        let Some(obj) = json_to_content(meta_v) else { continue };
        let role_str = obj.get("role").and_then(|r| r.as_str()).unwrap_or("assistant");
        let ts = obj.get("time").and_then(|t| ts_to_ms_v(t));

        // 优先：消息自身带 parts（旧式）
        let mut blocks: Vec<serde_json::Value> = Vec::new();
        if let Some(serde_json::Value::Array(parts)) = obj.get("parts") {
            for p in parts {
                if p.get("text").is_some() {
                    blocks.push(serde_json::json!({"type": "text", "text": p["text"]}));
                }
            }
        }
        // 新式：part 表按 message_id 关联
        if blocks.is_empty() {
            for (pmid, pval) in &part_rows {
                if mid.is_some() && pmid != mid.as_deref().unwrap() {
                    continue;
                }
                let Some(p) = json_to_content(pval.clone()) else { continue };
                match p.get("type").and_then(|t| t.as_str()) {
                    Some("text") => {
                        if let Some(text) = p.get("text").and_then(|t| t.as_str()) {
                            blocks.push(serde_json::json!({"type": "text", "text": text}));
                        }
                    }
                    Some("tool") => blocks.push(serde_json::json!({
                        "type": "tool_use",
                        "name": p.get("tool").cloned().unwrap_or(serde_json::json!("tool")),
                        "input": p.get("state").cloned().unwrap_or(serde_json::Value::Null),
                    })),
                    _ => {}
                }
            }
        }
        if blocks.is_empty() && mid.is_none() {
            // 无 part 表且无 parts：回退读 content 字段
            if let Some(c) = obj.get("content") {
                blocks.push(serde_json::json!({"type": "text", "text": c}));
            }
        }
        if blocks.is_empty() {
            continue;
        }
        let text: String = blocks
            .iter()
            .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
            .collect::<Vec<_>>()
            .join("\n");
        if text.trim().is_empty() {
            continue;
        }
        let line = serde_json::json!({
            "role": role_str,
            "message": {"role": role_str, "content": blocks},
        });
        if let Some(n) = normalize_line(&line) {
            messages.push(Message { seq: messages.len(), role: n.role, ts, text: n.text, blocks: n.blocks });
        }
    }
    messages
}

fn ts_to_ms_v(v: &serde_json::Value) -> Option<i64> {
    match v {
        serde_json::Value::Number(n) => n.as_i64().map(|ms| if ms > 1_000_000_000_000 { ms } else { ms * 1000 }),
        serde_json::Value::Object(o) => o
            .get("start")
            .and_then(|s| s.as_i64())
            .map(|ms| if ms > 1_000_000_000_000 { ms } else { ms * 1000 }),
        _ => None,
    }
}

fn list_legacy(root: &Path) -> Vec<SessionMeta> {
    let mut out = Vec::new();
    let proj_root = root.join("project");
    if !proj_root.exists() {
        return out;
    }
    for dir in fs::read_dir(&proj_root).into_iter().flatten().flatten() {
        let sess_dir = dir.path().join("storage").join("session").join("session");
        let msg_dir = dir.path().join("storage").join("session").join("message");
        if !sess_dir.exists() {
            continue;
        }
        let project_path = crate::providers::codebuddy::url_decode(&dir.file_name().to_string_lossy());
        for f in fs::read_dir(&sess_dir).into_iter().flatten().flatten() {
            let fp = f.path();
            if fp.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Ok(bytes) = fs::read(&fp) else { continue };
            let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes) else { continue };
            let native_id = v
                .get("id")
                .and_then(|i| i.as_str())
                .map(String::from)
                .unwrap_or_else(|| fp.file_stem().unwrap_or_default().to_string_lossy().to_string());
            let mut count = 0usize;
            if msg_dir.exists() {
                for mf in fs::read_dir(&msg_dir).into_iter().flatten().flatten() {
                    if let Ok(m) = serde_json::from_slice::<serde_json::Value>(&fs::read(mf.path()).unwrap_or_default()) {
                        let sid = m.get("sessionID").or_else(|| m.get("sessionId")).and_then(|s| s.as_str()).unwrap_or("");
                        if sid == native_id {
                            count += 1;
                        }
                    }
                }
            }
            out.push(SessionMeta {
                id: format!("{}:{}", OPENCODE, native_id),
                provider: OPENCODE,
                native_id,
                project_path: v.get("directory").and_then(|d| d.as_str()).map(String::from).unwrap_or_else(|| project_path.clone()),
                project_kind: crate::providers::PROJECT_WORKSPACE,
                project_name: None,
                title: v.get("title").and_then(|t| t.as_str()).map(String::from).unwrap_or_else(|| "（无标题）".into()),
                started_at: v.get("timeCreated").and_then(|t| t.as_str()).and_then(|s| chrono_like_parse(s).ok()),
                updated_at: v.get("timeUpdated").and_then(|t| t.as_str()).and_then(|s| chrono_like_parse(s).ok()),
                message_count: count,
                source: "local",
            });
        }
    }
    out
}

fn read_legacy(root: &Path, native_id: &str) -> Vec<Message> {
    let mut messages = Vec::new();
    let proj_root = root.join("project");
    if !proj_root.exists() {
        return messages;
    }
    for dir in fs::read_dir(&proj_root).into_iter().flatten().flatten() {
        let msg_dir = dir.path().join("storage").join("session").join("message");
        if !msg_dir.exists() {
            continue;
        }
        let mut items: Vec<(i64, serde_json::Value)> = Vec::new();
        for mf in fs::read_dir(&msg_dir).into_iter().flatten().flatten() {
            let Ok(bytes) = fs::read(mf.path()) else { continue };
            let Ok(m) = serde_json::from_slice::<serde_json::Value>(&bytes) else { continue };
            let sid = m.get("sessionID").or_else(|| m.get("sessionId")).and_then(|s| s.as_str()).unwrap_or("");
            if sid == native_id {
                let ts = m.get("timeCreated").and_then(|t| t.as_str()).and_then(|s| chrono_like_parse(s).ok()).unwrap_or(0);
                items.push((ts, m));
            }
        }
        if items.is_empty() {
            continue;
        }
        items.sort_by_key(|(t, _)| *t);
        for (ts, m) in items {
            let role = m.get("role").and_then(|r| r.as_str()).unwrap_or("assistant");
            let content = m.get("parts").cloned().unwrap_or_else(|| m.get("content").cloned().unwrap_or(serde_json::Value::Null));
            let line = serde_json::json!({
                "role": role,
                "message": {"role": role, "content": content},
            });
            if let Some(n) = normalize_line(&line) {
                messages.push(Message { seq: messages.len(), role: n.role, ts: Some(ts), text: n.text, blocks: n.blocks });
            }
        }
        if !messages.is_empty() {
            break;
        }
    }
    messages
}

//! Trae / TRAE SOLO 适配器（四级降级链）
//!  ① Config.trae_key 已配置 → SQLCipher 解密 ModularData/ai-agent/database.db
//!  ② 降级读旧版 User/globalStorage/state.vscdb（key: memento/icube-ai-agent-storage）
//!  ③ 旧版 workspaceStorage/*/state.vscdb
//!  ④ 仅元数据
use super::{LaunchSpec, Provider, SessionMeta, TRAE};
use crate::common::{title_from, Message};
use crate::paths;
use rusqlite::Connection;
use std::path::{Path, PathBuf};

pub struct TraeProvider;

const MEMENTO_KEY: &str = "memento/icube-ai-agent-storage";

impl Provider for TraeProvider {
    fn id(&self) -> &'static str { TRAE }
    fn label(&self) -> &'static str { "Trae / TRAE SOLO" }

    fn detect(&self) -> paths::Availability {
        let roots = paths::trae_roots(&crate::config());
        let mut avail = paths::Availability {
            available: false,
            label: self.label(),
            roots: vec![],
            encrypted: false,
            legacy: false,
        };
        for root in roots {
            if !root.exists() {
                continue;
            }
            avail.roots.push(root.display().to_string());
            if !find_dbs(&root).is_empty() {
                avail.encrypted = true;
            }
            if !find_vscdbs(&root).is_empty() {
                avail.legacy = true;
            }
        }
        avail.available = avail.encrypted || avail.legacy;
        avail
    }

    fn list_sessions(&self) -> Vec<SessionMeta> {
        let mut out = Vec::new();
        let cfg = crate::config();
        let key = resolved_key(&cfg);
        for root in paths::trae_roots(&cfg) {
            if !root.exists() {
                continue;
            }
            // ① 加密库（有密钥才可读）
            if let Some(k) = &key {
                for db in find_dbs(&root) {
                    if let Ok(dec) = decrypt_cached(&db, Some(k)) {
                        out.extend(list_encrypted(&dec, &root));
                    }
                }
            }
            // ②③ 旧版
            for vscdb in find_vscdbs(&root) {
                out.extend(list_legacy(&vscdb));
            }
        }
        out
    }

    fn read_session(&self, native_id: &str) -> Vec<Message> {
        let cfg = crate::config();
        let key = resolved_key(&cfg);
        for root in paths::trae_roots(&cfg) {
            if !root.exists() {
                continue;
            }
            if let Some(k) = &key {
                for db in find_dbs(&root) {
                    if let Ok(dec) = decrypt_cached(&db, Some(k)) {
                        let msgs = read_encrypted_messages(&dec, native_id);
                        if !msgs.is_empty() {
                            return msgs;
                        }
                    }
                }
            }
            for vscdb in find_vscdbs(&root) {
                let msgs = read_legacy_messages(&vscdb, native_id);
                if !msgs.is_empty() {
                    return msgs;
                }
            }
        }
        vec![]
    }

    // Trae 无 CLI resume：打开 IDE + 通知
    fn resume_spec(&self, meta: &SessionMeta) -> Option<LaunchSpec> {
        Some(LaunchSpec {
            exe: find_trae_exe().unwrap_or_else(|| "trae".into()),
            args: vec![],
            cwd: meta.project_path.clone().into(),
            needs_terminal: false,
            gui_only: true,
            session_title: Some(meta.title.clone()),
            stdin: None,
        })
    }

    fn inject_spec(&self, bundle: &str, task: &str, _meta: Option<&SessionMeta>) -> Option<LaunchSpec> {
        Some(LaunchSpec {
            exe: find_trae_exe().unwrap_or_else(|| "trae".into()),
            args: vec![],
            cwd: None,
            needs_terminal: false,
            gui_only: true,
            session_title: None,
            stdin: None,
        }
        .with_stdin(bundle, task))
    }
}

/// 密钥解析：显式配置优先，否则自动发现（缓存 → 进程内存扫描）
/// 注意：调用方已持有 config() 的 MutexGuard，此处绝不能再调 config()（不可重入，会死锁）
fn resolved_key(cfg: &crate::Config) -> Option<String> {
    if let Some(k) = cfg.trae_key.clone() {
        return Some(k);
    }
    if let Some(k) = paths::trae_key_env() {
        return Some(k);
    }
    for root in paths::trae_roots(cfg) {
        let db = root.join("ModularData").join("ai-agent").join("database.db");
        if db.exists() {
            let cache = std::env::temp_dir().join("unifychat");
            if let Ok(k) = crate::keyfind::resolve(&db, &cache) {
                return Some(k);
            }
        }
    }
    None
}

fn find_dbs(root: &Path) -> Vec<PathBuf> {
    let dir = root.join("ModularData").join("ai-agent");
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for f in rd.flatten() {
            let name = f.file_name().to_string_lossy().to_string();
            if name == "database.db" || (name.starts_with("database") && name.ends_with(".db")) {
                out.push(f.path());
            }
        }
    }
    out
}

fn find_vscdbs(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let g = root.join("User").join("globalStorage").join("state.vscdb");
    if g.exists() {
        out.push(g);
    }
    let ws = root.join("User").join("workspaceStorage");
    if ws.exists() {
        for d in std::fs::read_dir(&ws).into_iter().flatten().flatten() {
            let f = d.path().join("state.vscdb");
            if f.exists() {
                out.push(f);
            }
        }
    }
    out
}

/// 解密（带缓存）：以"临时目录/dec-<路径哈希>-<文件名>"为副本，mtime 更旧才重解
/// 缓存名含完整路径哈希，避免不同目录下同名 db（如真实库与测试 fixture）缓存冲突
fn decrypt_cached(db: &Path, key: Option<&str>) -> Result<PathBuf, String> {
    let Some(key) = key else { return Err("NEED_KEY".into()) };
    let tmp = std::env::temp_dir().join("unifychat-dec");
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    // 64 位 FNV-1a 路径哈希
    let mut h: u64 = 0xcbf29ce484222325;
    for b in db.to_string_lossy().as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    let out = tmp.join(format!("dec-{:016x}-{}", h, db.file_name().unwrap_or_default().to_string_lossy()));
    if out.exists() {
        let src_mtime = std::fs::metadata(db).and_then(|m| m.modified()).ok();
        let dst_mtime = std::fs::metadata(&out).and_then(|m| m.modified()).ok();
        if let (Some(s), Some(d)) = (src_mtime, dst_mtime) {
            if d >= s {
                return Ok(out);
            }
        }
    }
    crate::sqlcipher::decrypt_to(db, key, &out)?;
    Ok(out)
}

fn open_readonly(p: &Path) -> Result<Connection, rusqlite::Error> {
    Connection::open_with_flags(p, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
}

/// 加密库（解密副本）会话列表：防御式列名嗅探
pub(crate) fn list_encrypted(decrypted: &Path, _root: &Path) -> Vec<SessionMeta> {
    let mut out = Vec::new();
    let Ok(conn) = open_readonly(decrypted) else { return out };
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type='table'")
        .and_then(|mut st| st.query_map([], |r| r.get::<_, String>(0)).map(|rows| rows.filter_map(Result::ok).collect()))
        .unwrap_or_default();
    let sess_table = tables
        .iter()
        .find(|t| t.starts_with("chat_session"))
        .or_else(|| tables.iter().find(|t| t.to_lowercase().contains("session") && !t.to_lowercase().contains("goal") && !t.to_lowercase().contains("turn") && !t.to_lowercase().contains("message")));
    let Some(sess_table) = sess_table else { return out };

    let names: Vec<String> = conn
        .prepare(&format!("PRAGMA table_info(\"{}\")", sess_table))
        .and_then(|mut st| st.query_map([], |r| r.get::<_, String>(1)).map(|rows| rows.filter_map(Result::ok).collect()))
        .unwrap_or_default();
    let pick = |cands: &[&str]| -> Option<String> {
        cands.iter().find(|c| names.iter().any(|n| n.eq_ignore_ascii_case(c))).map(|c| {
            names.iter().find(|n| n.eq_ignore_ascii_case(c)).unwrap().clone()
        })
    };
    let Some(c_id) = pick(&["session_id", "id", "sessionid"]) else { return out };
    let c_title = pick(&["title", "name", "summary"]);
    let c_proj = pick(&["project_path", "workdir", "workspace", "cwd"]);
    let c_created = pick(&["created_at", "create_time", "start_time", "created"]);
    let c_updated = pick(&["updated_at", "update_time", "end_time", "updated"]);

    // 消息计数：找消息表（有 session_id 列的 message/turn 类表），GROUP BY 统计填进 meta
    let msg_counts: std::collections::HashMap<String, usize> = tables
        .iter()
        .filter(|t| {
            let l = t.to_lowercase();
            (l.contains("message") || l.contains("chat_msg") || l.contains("turn")) && !l.contains("session")
        })
        .filter_map(|t| {
            let cols: Vec<String> = conn
                .prepare(&format!("PRAGMA table_info(\"{t}\")"))
                .and_then(|mut st| st.query_map([], |r| r.get::<_, String>(1)).map(|rows| rows.filter_map(Result::ok).collect()))
                .unwrap_or_default();
            let sid = ["session_id", "sessionid", "session"].iter().find(|c| cols.iter().any(|n| n.eq_ignore_ascii_case(c)))?;
            let m: std::collections::HashMap<String, usize> = conn
                .prepare(&format!("SELECT {sid}, COUNT(*) FROM \"{t}\" GROUP BY {sid}"))
                .and_then(|mut st| {
                    st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, usize>(1)?)))
                        .map(|rows| rows.filter_map(Result::ok).collect())
                })
                .unwrap_or_default();
            Some(m)
        })
        .next()
        .unwrap_or_default();

    let sql = format!(
        "SELECT {id}, {title}, {proj}, {created}, {updated} FROM \"{t}\"",
        id = c_id,
        title = c_title.clone().unwrap_or_else(|| "NULL".into()),
        proj = c_proj.clone().unwrap_or_else(|| "NULL".into()),
        created = c_created.clone().unwrap_or_else(|| "NULL".into()),
        updated = c_updated.clone().unwrap_or_else(|| "NULL".into()),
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
        let (id, title, proj, created, updated) = row;
        let Some(native_id) = id else { continue };
        let started = ts_to_ms(created);
        let mcount = msg_counts.get(&native_id).copied().unwrap_or(0);
        out.push(SessionMeta {
            id: format!("{}:{}", TRAE, native_id),
            provider: TRAE,
            native_id,
            project_path: proj.unwrap_or_default(),
            project_kind: crate::providers::PROJECT_WORKSPACE,
            project_name: None,
            title: title.filter(|t| !t.is_empty()).unwrap_or_else(|| "（无标题）".into()),
            started_at: started,
            updated_at: ts_to_ms(updated).or(started),
            message_count: mcount,
            source: "local",
        });
    }
    out
}

fn ts_to_ms(v: Option<rusqlite::types::Value>) -> Option<i64> {
    use rusqlite::types::Value as V;
    match v? {
        V::Integer(n) => Some(if n > 1_000_000_000_000 { n } else { n * 1000 }),
        V::Real(n) => Some((n * 1000.0) as i64),
        V::Text(s) => crate::common::chrono_like_parse(&s).or_else(|_| s.parse::<i64>()).ok(),
        _ => None,
    }
}

/// 加密库消息读取：chat_message_* / history_v2 / *message* 表候选
pub(crate) fn read_encrypted_messages(decrypted: &Path, native_id: &str) -> Vec<Message> {
    let mut messages = Vec::new();
    let Ok(conn) = open_readonly(decrypted) else { return messages };
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type='table'")
        .and_then(|mut st| st.query_map([], |r| r.get::<_, String>(0)).map(|rows| rows.filter_map(Result::ok).collect()))
        .unwrap_or_default();
    let cand: Vec<&String> = tables.iter().filter(|t| t.starts_with("chat_message") || t.starts_with("history_v2") || t.to_lowercase().contains("message")).collect();
    for table in cand {
        let names: Vec<String> = conn
            .prepare(&format!("PRAGMA table_info(\"{}\")", table))
            .and_then(|mut st| st.query_map([], |r| r.get::<_, String>(1)).map(|rows| rows.filter_map(Result::ok).collect()))
            .unwrap_or_default();
        let pick = |cands: &[&str]| -> Option<String> {
            cands.iter().find(|c| names.iter().any(|n| n.eq_ignore_ascii_case(c))).map(|c| {
                names.iter().find(|n| n.eq_ignore_ascii_case(c)).unwrap().clone()
            })
        };
        let c_sess = pick(&["session_id", "sessionid", "chat_id", "session"]);
        let c_json = pick(&["content", "payload", "data", "messages", "value"]);
        let c_role = pick(&["role", "sender", "author"]);
        let c_text = pick(&["text", "content_text"]);
        let c_time = pick(&["created_at", "time", "create_time", "timestamp"]);
        let mut sql = format!("SELECT {json}, {role}, {text}, {time} FROM \"{t}\"",
            json = c_json.clone().unwrap_or_else(|| "NULL".into()),
            role = c_role.clone().unwrap_or_else(|| "NULL".into()),
            text = c_text.clone().unwrap_or_else(|| "NULL".into()),
            time = c_time.clone().unwrap_or_else(|| "NULL".into()),
            t = table);
        if let Some(c) = &c_sess {
            sql.push_str(&format!(" WHERE \"{}\" = ?1", c));
        }
        let Ok(mut st) = conn.prepare(&sql) else { continue };
        let binder: Vec<String> = if c_sess.is_some() { vec![native_id.to_string()] } else { vec![] };
        let rows = st.query_map(
            rusqlite::params_from_iter(binder.iter()),
            |r| -> rusqlite::Result<(Option<rusqlite::types::Value>, Option<String>, Option<String>, Option<rusqlite::types::Value>)> {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            },
        );
        for row in rows.into_iter().flatten().flatten() {
            let (json_v, role, text, time) = row;
            let mut role = role.unwrap_or_default().to_lowercase();
            if role.contains("agent") || role.contains("bot") || role.contains("model") {
                role = "assistant".into();
            } else if role.contains("me") || role.contains("mine") || role.contains("user") {
                role = "user".into();
            }
            let mut text = text.unwrap_or_default();
            let mut blocks = Vec::new();
            if let Some(jv) = json_v {
                match jv {
                    rusqlite::types::Value::Text(s) => parse_json_message(&s, &mut text, &mut blocks),
                    rusqlite::types::Value::Blob(b) => {
                        if let Ok(s) = String::from_utf8(b) {
                            parse_json_message(&s, &mut text, &mut blocks)
                        }
                    }
                    _ => {}
                }
            }
            if role.is_empty() && text.is_empty() {
                continue;
            }
            if role.is_empty() {
                role = "assistant".into();
            }
            messages.push(Message {
                seq: messages.len(),
                role: crate::common::Role::User,
                ts: ts_to_ms(time),
                text,
                blocks,
            }
            .with_role_str(&role));
        }
        if !messages.is_empty() {
            break;
        }
    }
    messages
}

fn parse_json_message(s: &str, text: &mut String, blocks: &mut Vec<crate::common::Block>) {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(s) else {
        if text.is_empty() {
            *text = s.chars().take(8000).collect();
        }
        return;
    };
    // 支持 raw_messages[] / content[] / 数组 / {text}
    let arr = v
        .get("raw_messages")
        .and_then(|m| m.as_array())
        .or_else(|| v.get("content").and_then(|m| m.as_array()))
        .or_else(|| v.as_array());
    if let Some(arr) = arr {
        let mut parts = Vec::new();
        for b in arr {
            if let Some(t) = b.get("text").and_then(|t| t.as_str()) {
                parts.push(t.to_string());
            } else if let Some(c) = b.get("content") {
                match c {
                    serde_json::Value::String(s) => parts.push(s.clone()),
                    serde_json::Value::Null => {}
                    other => parts.push(other.to_string()),
                }
            } else if b.is_object() {
                blocks.push(crate::common::Block {
                    kind: "json".into(),
                    text: String::new(),
                    name: None,
                    input: Some(b.clone()),
                });
            } else if let Some(s) = b.as_str() {
                parts.push(s.to_string());
            }
        }
        if !parts.is_empty() && text.is_empty() {
            *text = parts.join("\n");
        }
    } else if let Some(t) = v.get("text").and_then(|t| t.as_str()) {
        if text.is_empty() {
            *text = t.to_string();
        }
    } else if text.is_empty() {
        *text = serde_json::to_string(&v).unwrap_or_default().chars().take(8000).collect();
    }
}

/// 旧版 memento JSON：assistant 内容藏在 agentTaskContent.proposal / guideline.planItems
pub(crate) fn read_legacy_messages(vscdb: &Path, native_id: &str) -> Vec<Message> {
    let mut messages = Vec::new();
    let Ok(conn) = open_readonly(vscdb) else { return messages };
    let value: Option<String> = conn
        .prepare("SELECT value FROM ItemTable WHERE key = ?1")
        .and_then(|mut st| st.query_row([MEMENTO_KEY], |r| r.get(0)))
        .ok();
    let Some(value) = value else { return messages };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&value) else { return messages };
    let list = v.get("list").and_then(|l| l.as_array()).cloned().unwrap_or_default();
    let sess = list
        .into_iter()
        .find(|s| s.get("sessionId").and_then(|i| i.as_str()) == Some(native_id));
    let Some(sess) = sess else { return messages };
    let msgs = sess.get("messages").and_then(|m| m.as_array()).cloned().unwrap_or_default();
    for m in msgs {
        let role_str = m.get("role").and_then(|r| r.as_str()).unwrap_or("assistant");
        let mut text = m.get("content").and_then(|c| c.as_str()).unwrap_or("").to_string();
        if role_str == "assistant" && text.is_empty() {
            if let Some(atc) = m.get("agentTaskContent") {
                let mut parts = Vec::new();
                if let Some(p) = atc.get("proposal").and_then(|p| p.as_str()) {
                    parts.push(p.to_string());
                }
                if let Some(items) = atc.get("guideline").and_then(|g| g.get("planItems")).and_then(|g| g.as_array()) {
                    for it in items {
                        let thought = it.get("thought").and_then(|t| t.as_str()).unwrap_or("");
                        let tool = it.get("toolName").and_then(|t| t.as_str()).unwrap_or("tool");
                        if !thought.is_empty() {
                            parts.push(format!("[{}] {}", tool, thought));
                        }
                    }
                }
                text = parts.join("\n");
            }
        }
        if text.is_empty() {
            continue;
        }
        messages.push(Message {
            seq: messages.len(),
            role: crate::common::Role::User,
            ts: None,
            text,
            blocks: vec![],
        }
        .with_role_str(role_str));
    }
    messages
}

/// 旧版 memento 会话列表
pub(crate) fn list_legacy(vscdb: &Path) -> Vec<SessionMeta> {
    let mut out = Vec::new();
    let Ok(conn) = open_readonly(vscdb) else { return out };
    let value: Option<String> = conn
        .prepare("SELECT value FROM ItemTable WHERE key = ?1")
        .and_then(|mut st| st.query_row([MEMENTO_KEY], |r| r.get(0)))
        .ok();
    let Some(value) = value else { return out };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&value) else { return out };
    let list = v.get("list").and_then(|l| l.as_array()).cloned().unwrap_or_default();
    for s in list {
        let Some(native_id) = s.get("sessionId").and_then(|i| i.as_str()).map(String::from) else { continue };
        let msgs = s.get("messages").and_then(|m| m.as_array()).cloned().unwrap_or_default();
        let title = msgs
            .iter()
            .find(|m| m.get("role").and_then(|r| r.as_str()) == Some("user") && m.get("content").and_then(|c| c.as_str()).is_some())
            .and_then(|m| m.get("content").and_then(|c| c.as_str()))
            .map(|c| title_from(c, 60))
            .unwrap_or_else(|| "（无标题）".into());
        out.push(SessionMeta {
            id: format!("{}:{}", TRAE, native_id),
            provider: TRAE,
            message_count: msgs.len(),
            native_id,
            project_path: String::new(),
            project_kind: crate::providers::PROJECT_WORKSPACE,
            project_name: None,
            title,
            started_at: s.get("createdAt").and_then(|t| t.as_i64()),
            updated_at: s.get("updatedAt").and_then(|t| t.as_i64()),
            source: "local",
        });
    }
    out
}

fn find_trae_exe() -> Option<String> {
    if cfg!(windows) {
        let localappdata = std::env::var("LOCALAPPDATA").ok()?;
        let cands = vec![
            format!("{}\\Programs\\Trae CN\\Trae CN.exe", localappdata),
            format!("{}\\Programs\\Trae\\Trae.exe", localappdata),
            "C:\\Program Files\\Trae CN\\Trae CN.exe".to_string(),
        ];
        for c in cands {
            if Path::new(&c).exists() {
                return Some(c);
            }
        }
    }
    None
}

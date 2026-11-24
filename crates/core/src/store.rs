//! 会话索引库（rusqlite bundled，含 FTS5 全文搜索）
//! Connection 非 Sync，用 Mutex 包装以支持后台扫描线程
use crate::common::Message;
use crate::providers::SessionMeta;
use rusqlite::{params, Connection};
use std::path::Path;
use std::sync::Mutex;

pub struct IndexStore {
    conn: Mutex<Connection>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub session: SessionMeta,
    pub seq: i64,
    pub snippet: String,
}

impl IndexStore {
    pub fn open(dir: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let conn = Connection::open(dir.join("index.db")).map_err(|e| e.to_string())?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS sessions(
               id TEXT PRIMARY KEY, provider TEXT, native_id TEXT, project_path TEXT,
               title TEXT, started_at INTEGER, updated_at INTEGER, message_count INTEGER,
               source TEXT DEFAULT 'local', cloud_status TEXT DEFAULT 'none', cloud_url TEXT,
               project_kind TEXT DEFAULT 'workspace', project_name TEXT
             );
             CREATE TABLE IF NOT EXISTS messages(
               session_id TEXT, seq INTEGER, role TEXT, ts INTEGER, content_text TEXT,
               PRIMARY KEY(session_id, seq)
             );
             CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
               content_text, session_id UNINDEXED, seq UNINDEXED, tokenize='unicode61'
             );
             CREATE TABLE IF NOT EXISTS files(
               id TEXT PRIMARY KEY, session_id TEXT, origin TEXT, remote_path TEXT,
               local_path TEXT, status TEXT DEFAULT 'pending', size INTEGER,
               downloaded_at INTEGER, error TEXT
             );
             CREATE TABLE IF NOT EXISTS provider_state(provider TEXT PRIMARY KEY, cursor TEXT);
             CREATE INDEX IF NOT EXISTS idx_sess_upd ON sessions(updated_at DESC);
             CREATE INDEX IF NOT EXISTS idx_sess_prov ON sessions(provider);",
        )
        .map_err(|e| e.to_string())?;
        // 旧库补列（幂等：列已存在则忽略）
        let _ = conn.execute("ALTER TABLE sessions ADD COLUMN project_kind TEXT DEFAULT 'workspace'", []);
        let _ = conn.execute("ALTER TABLE sessions ADD COLUMN project_name TEXT", []);
        Ok(IndexStore { conn: Mutex::new(conn) })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn upsert_session(&self, s: &SessionMeta, cloud_status: &str, cloud_url: &str) -> Result<(), String> {
        self.lock()
            .execute(
                "INSERT INTO sessions(id, provider, native_id, project_path, title, started_at, updated_at, message_count, source, cloud_status, cloud_url, project_kind, project_name)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
                 ON CONFLICT(id) DO UPDATE SET
                   title=excluded.title, updated_at=excluded.updated_at, message_count=excluded.message_count,
                   project_path=excluded.project_path, started_at=excluded.started_at,
                   cloud_status=excluded.cloud_status, cloud_url=excluded.cloud_url,
                   project_kind=excluded.project_kind, project_name=excluded.project_name",
                params![s.id, s.provider, s.native_id, s.project_path, s.title, s.started_at.unwrap_or(0), s.updated_at.unwrap_or(0), s.message_count, s.source, cloud_status, cloud_url, s.project_kind, s.project_name],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// 全量刷新某会话正文（搜索用）
    pub fn replace_messages(&self, session_id: &str, messages: &[Message]) -> Result<(), String> {
        let conn = self.lock();
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM messages WHERE session_id = ?1", params![session_id]).map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM messages_fts WHERE session_id = ?1", params![session_id]).map_err(|e| e.to_string())?;
        for m in messages {
            let text: String = m.text.chars().take(20000).collect();
            tx.execute(
                "INSERT INTO messages(session_id, seq, role, ts, content_text) VALUES(?1,?2,?3,?4,?5)",
                params![session_id, m.seq as i64, m.role.as_str(), m.ts.unwrap_or(0), text],
            )
            .map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO messages_fts(content_text, session_id, seq) VALUES(?1, ?2, ?3)",
                params![text, session_id, m.seq as i64],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())
    }

    pub fn list_sessions(&self, provider: Option<&str>, query: Option<&str>, cloud_only: bool) -> Result<Vec<SessionMeta>, String> {
        let mut next_param = 1;
        let (mut p_idx, mut match_idx, mut like_idx) = (0, 0, 0);
        let mut conditions = Vec::new();
        if provider.is_some() {
            p_idx = next_param;
            conditions.push(format!("provider = ?{}", p_idx));
            next_param += 1;
        }
        if cloud_only {
            conditions.push("cloud_status != 'none'".to_string());
        }
        if query.is_some() {
            match_idx = next_param;
            like_idx = next_param + 1;
            conditions.push(format!(
                "(id IN (SELECT DISTINCT session_id FROM messages_fts WHERE messages_fts MATCH ?{m}) OR title LIKE ?{l} OR project_path LIKE ?{l})",
                m = match_idx,
                l = like_idx
            ));
            next_param += 2;
        }
        let sql = format!(
            "SELECT id, provider, native_id, project_path, title, started_at, updated_at, message_count, source, project_kind, project_name FROM sessions {} ORDER BY updated_at DESC LIMIT 500",
            if conditions.is_empty() { String::new() } else { format!("WHERE {}", conditions.join(" AND ")) }
        );
        let conn = self.lock();
        let mut st = conn.prepare(&sql).map_err(|e| e.to_string())?;
        let mut binder: Vec<String> = Vec::new();
        if let Some(p) = provider {
            binder.push(p.to_string());
        }
        if let Some(q) = query {
            binder.push(fts_escape(q));
            binder.push(format!("%{}%", q));
        }
        let rows = st
            .query_map(rusqlite::params_from_iter(binder.iter()), row_to_session)
            .map_err(|e| e.to_string())?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn get_session(&self, id: &str) -> Option<SessionMeta> {
        let conn = self.lock();
        conn.query_row(
            "SELECT id, provider, native_id, project_path, title, started_at, updated_at, message_count, source, project_kind, project_name FROM sessions WHERE id = ?1",
            params![id],
            row_to_session,
        )
        .ok()
    }

    /// 全文搜索：FTS5 MATCH，零命中时回退 LIKE（unicode61 不切分 CJK，短中文词需 LIKE）
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>, String> {
        let fts = self.search_fts(query, limit)?;
        if !fts.is_empty() {
            return Ok(fts);
        }
        self.search_like(query, limit)
    }

    fn search_fts(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>, String> {
        let fts_query = fts_escape(query);
        let conn = self.lock();
        let mut st = conn
            .prepare(
                "SELECT s.id, s.provider, s.native_id, s.project_path, s.title, s.started_at, s.updated_at, s.message_count, s.source, s.project_kind, s.project_name,
                        f.seq, snippet(messages_fts, 0, '<<', '>>', '…', 12) AS snip
                 FROM messages_fts f JOIN sessions s ON s.id = f.session_id
                 WHERE messages_fts MATCH ?1 ORDER BY s.updated_at DESC LIMIT ?2",
            )
            .map_err(|e| e.to_string())?;
        let rows = st
            .query_map(params![fts_query, limit as i64], |r| {
                Ok(SearchHit {
                    session: row_to_session(r)?,
                    seq: r.get(11)?,
                    snippet: r.get(12)?,
                })
            })
            .map_err(|e| e.to_string())?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    fn search_like(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>, String> {
        let like = format!("%{}%", query.replace('%', ""));
        let conn = self.lock();
        let mut st = conn
            .prepare(
                "SELECT s.id, s.provider, s.native_id, s.project_path, s.title, s.started_at, s.updated_at, s.message_count, s.source, s.project_kind, s.project_name,
                        m.seq, substr(m.content_text, max(1, instr(m.content_text, ?1) - 40), 120)
                 FROM messages m JOIN sessions s ON s.id = m.session_id
                 WHERE m.content_text LIKE ?2 ORDER BY s.updated_at DESC LIMIT ?3",
            )
            .map_err(|e| e.to_string())?;
        let rows = st
            .query_map(params![query, like, limit as i64], |r| {
                Ok(SearchHit {
                    session: row_to_session(r)?,
                    seq: r.get(11)?,
                    snippet: r.get(12)?,
                })
            })
            .map_err(|e| e.to_string())?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn upsert_file(&self, f: &FileRecord) -> Result<(), String> {
        self.lock()
            .execute(
                "INSERT INTO files(id, session_id, origin, remote_path, local_path, status, size, downloaded_at, error)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)
                 ON CONFLICT(id) DO UPDATE SET status=excluded.status, local_path=excluded.local_path,
                   downloaded_at=excluded.downloaded_at, error=excluded.error, size=excluded.size",
                params![f.id, f.session_id, f.origin, f.remote_path, f.local_path, f.status, f.size, f.downloaded_at, f.error],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn list_files(&self, session_id: Option<&str>) -> Result<Vec<FileRecord>, String> {
        let (sql, needs_filter) = if session_id.is_some() {
            ("SELECT id, session_id, origin, remote_path, local_path, status, size, downloaded_at, error FROM files WHERE session_id = ?1 ORDER BY downloaded_at DESC", true)
        } else {
            ("SELECT id, session_id, origin, remote_path, local_path, status, size, downloaded_at, error FROM files ORDER BY downloaded_at DESC LIMIT 200", false)
        };
        let conn = self.lock();
        let mut st = conn.prepare(sql).map_err(|e| e.to_string())?;
        let out: Vec<FileRecord> = if needs_filter {
            let rows = st.query_map(params![session_id.unwrap()], row_to_file).map_err(|e| e.to_string())?;
            rows.filter_map(Result::ok).collect()
        } else {
            let rows = st.query_map([], row_to_file).map_err(|e| e.to_string())?;
            rows.filter_map(Result::ok).collect()
        };
        Ok(out)
    }

    pub fn set_cloud_status(&self, id: &str, status: &str, cloud_url: Option<&str>) -> Result<(), String> {
        let conn = self.lock();
        match cloud_url {
            Some(u) => conn.execute("UPDATE sessions SET cloud_status = ?1, cloud_url = ?2 WHERE id = ?3", params![status, u, id]),
            None => conn.execute("UPDATE sessions SET cloud_status = ?1 WHERE id = ?2", params![status, id]),
        }
        .map(|_| ())
        .map_err(|e| e.to_string())
    }
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileRecord {
    pub id: String,
    pub session_id: String,
    pub origin: String,
    pub remote_path: String,
    pub local_path: String,
    pub status: String,
    pub size: i64,
    pub downloaded_at: i64,
    pub error: String,
}

fn leak_str(s: &str) -> &'static str {
    Box::leak(s.to_string().into_boxed_str())
}

fn row_to_session(r: &rusqlite::Row) -> rusqlite::Result<SessionMeta> {
    Ok(SessionMeta {
        id: r.get(0)?,
        provider: leak_provider(r.get::<_, String>(1)?.as_str()),
        native_id: r.get(2)?,
        project_path: r.get(3)?,
        project_kind: leak_str(r.get::<_, String>(9)?.as_str()),
        project_name: r.get(10)?,
        title: r.get(4)?,
        started_at: Some(r.get(5)?).filter(|t| *t > 0),
        updated_at: Some(r.get(6)?).filter(|t| *t > 0),
        message_count: r.get::<_, i64>(7)? as usize,
        source: leak_provider(r.get::<_, String>(8)?.as_str()),
    })
}

fn row_to_file(r: &rusqlite::Row) -> rusqlite::Result<FileRecord> {
    Ok(FileRecord {
        id: r.get(0)?,
        session_id: r.get(1)?,
        origin: r.get(2)?,
        remote_path: r.get(3)?,
        local_path: r.get(4)?,
        status: r.get(5)?,
        size: r.get(6)?,
        downloaded_at: r.get(7)?,
        error: r.get(8)?,
    })
}

// FTS5 查询词转义：用户输入按整词处理，避免语法错误
fn fts_escape(q: &str) -> String {
    let words: Vec<&str> = q.split_whitespace().collect();
    if words.is_empty() {
        return q.to_string();
    }
    words.iter().map(|w| format!("\"{}\"", w.replace('"', ""))).collect::<Vec<_>>().join(" ")
}

fn leak_provider(s: &str) -> &'static str {
    match s {
        "codebuddy" => crate::providers::CODEBUDDY,
        "trae" => crate::providers::TRAE,
        "dsh" => crate::providers::DSH,
        "opencode" => crate::providers::OPENCODE,
        _ => Box::leak(s.to_string().into_boxed_str()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::{Message, Role};

    fn meta(id: &str, provider: &'static str, title: &str) -> SessionMeta {
        SessionMeta {
            id: id.into(),
            provider,
            native_id: id.into(),
            project_path: "/p".into(),
            project_kind: crate::providers::PROJECT_WORKSPACE,
            project_name: None,
            title: title.into(),
            started_at: None,
            updated_at: Some(1),
            message_count: 0,
            source: "local",
        }
    }

    #[test]
    fn upsert_search_filter() {
        let d = tempfile::tempdir().unwrap();
        let store = IndexStore::open(d.path()).unwrap();
        store.upsert_session(&meta("codebuddy:x", crate::providers::CODEBUDDY, "登录页"), "none", "").unwrap();
        store.upsert_session(&meta("dsh:y", crate::providers::DSH, "爬虫"), "none", "").unwrap();
        store.replace_messages("codebuddy:x", &[Message { seq: 0, role: Role::User, ts: None, text: "修复登录表单校验".into(), blocks: vec![] }]).unwrap();
        assert_eq!(store.list_sessions(None, None, false).unwrap().len(), 2);
        assert_eq!(store.list_sessions(Some("dsh"), None, false).unwrap().len(), 1);
        let hits = store.search("登录", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert!(hits[0].snippet.contains("登录"));
        assert!(store.get_session("codebuddy:x").is_some());
    }
}

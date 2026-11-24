//! 集成测试：四工具适配器（fixtures）+ SQLCipher 解密 + 扫描聚合
//! 注意：Config 为全局状态，所有断言放单线程单个测试函数中
use unifychat_core::config;
use unifychat_core::providers::{provider_by_id, Provider, CODEBUDDY, DSH, OPENCODE, TRAE};
use unifychat_core::sqlcipher;
use unifychat_core::store::IndexStore;
use std::path::PathBuf;
use std::sync::Arc;

fn fix(p: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures").join(p)
}

#[test]
fn full_pipeline() {
    // ---- 配置路径重定向 ----
    let mut cfg = config().clone();
    cfg.path_overrides.insert("codebuddy".into(), fix("codebuddy").display().to_string());
    cfg.path_overrides.insert("dsh".into(), fix("dsh").display().to_string());
    cfg.path_overrides.insert("opencode".into(), fix("opencode").display().to_string());
    cfg.path_overrides.insert("trae".into(), fix("Trae CN").display().to_string());
    let key = std::fs::read_to_string(fix("trae-key.txt")).unwrap().trim().to_string();
    cfg.trae_key = Some(key);
    unifychat_core::set_config(cfg);

    // ---- CodeBuddy ----
    let cb = provider_by_id(CODEBUDDY).unwrap();
    let sessions = cb.list_sessions();
    assert_eq!(sessions.len(), 3, "codebuddy sessions");
    let s = sessions.iter().find(|x| x.native_id == "sess-a1").unwrap();
    assert!(s.title.contains("React"), "title: {}", s.title);
    assert_eq!(s.project_path, "D:\\work\\my-app");
    assert_eq!(s.project_kind, "workspace", "CLI cwd 会话为工作区概念");
    assert!(s.project_name.is_none());
    // WorkBuddy 生态：行内带 projectName → 协作项目概念
    let wb = sessions.iter().find(|x| x.native_id == "sess-wb1").unwrap();
    assert_eq!(wb.project_kind, "project", "带 projectName 的会话为协作项目概念");
    assert_eq!(wb.project_name.as_deref(), Some("商城重构"));
    assert_eq!(wb.project_path, "D:\\work\\mall-admin");
    let msgs = cb.read_session("sess-a1");
    assert_eq!(msgs.len(), 4);
    assert!(msgs[1].text.contains("创建项目结构"));

    // ---- DSH ----
    let dsh = provider_by_id(DSH).unwrap();
    let sessions = dsh.list_sessions();
    assert_eq!(sessions.len(), 2);
    let s = sessions.iter().find(|x| x.native_id == "dsh-001").unwrap();
    assert!(s.title.contains("爬虫"));
    assert_eq!(s.project_path, "D:\\work\\spider");
    assert_eq!(dsh.read_session("dsh-001").len(), 3);

    // ---- OpenCode（新版 SQLite）----
    let oc = provider_by_id(OPENCODE).unwrap();
    let sessions = oc.list_sessions();
    assert_eq!(sessions.len(), 2, "opencode sessions");
    let s = sessions.iter().find(|x| x.native_id == "oc-001").unwrap();
    assert_eq!(s.title, "设计 REST API");
    assert_eq!(s.message_count, 2);
    assert_eq!(oc.read_session("oc-001").len(), 2);

    // ---- Trae：SQLCipher 解密 + 旧版 memento ----
    let trae = provider_by_id(TRAE).unwrap();
    let sessions = trae.list_sessions();
    let enc = sessions.iter().find(|x| x.native_id == "trae-enc-1");
    assert!(enc.is_some(), "trae encrypted session should be listed");
    let legacy = sessions.iter().find(|x| x.native_id == "trae-legacy-1");
    assert!(legacy.is_some(), "trae legacy session should be listed");
    let legacy_msgs = trae.read_session("trae-legacy-1");
    assert_eq!(legacy_msgs.len(), 2);
    assert!(legacy_msgs[1].text.contains("TodoList"));

    // 加密库直接解密验证
    let enc_db = fix("Trae CN").join("ModularData").join("ai-agent").join("database.db");
    let out = std::env::temp_dir().join("unify-rs-test-dec.db");
    let trae_key = config().trae_key.clone().unwrap();
    sqlcipher::decrypt_to(&enc_db, &trae_key, &out).expect("decrypt");
    let conn = rusqlite::Connection::open_with_flags(&out, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM chat_message", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 2);
    drop(conn);
    let _ = std::fs::remove_file(&out);

    // ---- 扫描聚合 + 索引搜索 ----
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(IndexStore::open(dir.path()).unwrap());
    let scanner = unifychat_core::scanner::Scanner::new(unifychat_core::providers::all_providers());
    let changed = scanner.scan_once(&store);
    assert!(changed >= 4, "至少索引了 4 个会话的正文，实际 {}", changed);
    let all = store.list_sessions(None, None, false).unwrap();
    assert!(all.len() >= 7, "聚合会话数 >=7（CodeBuddy2+DSH2+OpenCode2+Trae1），实际 {}", all.len());
    let hits = store.search("爬虫", 10).unwrap();
    assert!(!hits.is_empty(), "搜索'爬虫'应有命中");
    let hits2 = store.search("路由", 10).unwrap();
    assert!(!hits2.is_empty(), "搜索'路由'（LIKE 兜底）应有命中");

    // ---- 跳回 spec ----
    let cb_meta = cb.list_sessions().into_iter().find(|x| x.native_id == "sess-a1").unwrap();
    let spec = cb.resume_spec(&cb_meta).unwrap();
    assert_eq!(spec.args, vec!["--resume", "sess-a1"]);
    let dsh_meta = dsh.list_sessions().into_iter().find(|x| x.native_id == "dsh-001").unwrap();
    let spec2 = dsh.resume_spec(&dsh_meta).unwrap();
    assert_eq!(spec2.args, vec!["headless", "--session-id", "dsh-001", "继续这个会话"]);
    let trae_meta = sessions.into_iter().find(|x| x.native_id == "trae-enc-1").unwrap();
    let spec3 = trae.resume_spec(&trae_meta).unwrap();
    assert!(spec3.gui_only);
}

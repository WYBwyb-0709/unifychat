//! Tauri 命令层：把 unifychat-core 暴露给前端
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, OnceLock};
use unifychat_core::cloud::{CloudAction, CloudSync};
use unifychat_core::migration;
use unifychat_core::providers::{provider_by_id, SessionMeta};
use unifychat_core::resume;
use unifychat_core::scanner::Scanner;
use unifychat_core::store::{FileRecord, IndexStore, SearchHit};
use unifychat_core::{config, set_config};

struct App {
    store: Arc<IndexStore>,
    scanner: Arc<Scanner>,
    cloud: CloudSync,
    providers: Arc<Vec<Box<dyn unifychat_core::providers::Provider>>>,
    stop: Arc<AtomicBool>,
}

static APP: OnceLock<Arc<App>> = OnceLock::new();

/// 环境变量 → Config（开发/测试用，与 Electron 版约定一致）
pub fn init_config_from_env() {
    let mut c = config().clone();
    let dirs = [
        ("codebuddy", "UNIFY_CODEBUDDY_HOME"),
        ("dsh", "UNIFY_DSH_HOME"),
        ("opencode", "UNIFY_OPENCODE_HOME"),
        ("trae", "UNIFY_TRAE_ROOTS"),
    ];
    for (k, envk) in dirs {
        if let Ok(v) = std::env::var(envk) {
            if !v.is_empty() {
                c.path_overrides.insert(k.into(), v);
            }
        }
    }
    let cmds = [
        ("cmd_codebuddy", "UNIFY_CODEBUDDY_CMD"),
        ("cmd_opencode", "UNIFY_OPENCODE_CMD"),
        ("cmd_dsh", "UNIFY_DSH_CMD"),
    ];
    for (k, envk) in cmds {
        if let Ok(v) = std::env::var(envk) {
            if !v.is_empty() {
                match k {
                    "cmd_codebuddy" => c.cmd_codebuddy = Some(v),
                    "cmd_opencode" => c.cmd_opencode = Some(v),
                    "cmd_dsh" => c.cmd_dsh = Some(v),
                    _ => {}
                }
            }
        }
    }
    if let Ok(v) = std::env::var("UNIFY_TRAE_KEY") {
        if !v.is_empty() {
            c.trae_key = Some(v);
        }
    }
    set_config(c);
}

fn app() -> &'static Arc<App> {
    APP.get_or_init(|| {
        let providers = Arc::new(unifychat_core::providers::all_providers());
        let store_dir = dirs_index();
        let store = Arc::new(IndexStore::open(&store_dir).expect("索引库初始化失败"));
        let scanner = Arc::new(Scanner::new(unifychat_core::providers::all_providers()));
        let cloud = CloudSync::new(Arc::clone(&store), downloads_dir(), config().workbuddy_cookie.clone());
        let stop = Arc::new(AtomicBool::new(false));
        let app = Arc::new(App { store, scanner, cloud, providers, stop });
        // 后台扫描线程（10s）
        let clone = Arc::clone(&app);
        let stop_flag = Arc::clone(&app.stop);
        let store_clone = Arc::clone(&clone.store);
        let scanner_clone = Arc::clone(&clone.scanner);
        std::thread::spawn(move || {
            while !stop_flag.load(std::sync::atomic::Ordering::Relaxed) {
                let _ = scanner_clone.scan_once(&store_clone);
                std::thread::sleep(std::time::Duration::from_millis(10000));
            }
        });
        app
    })
}

fn dirs_index() -> std::path::PathBuf {
    let base = std::env::var("APPDATA")
        .or_else(|_| std::env::var("HOME"))
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::path::PathBuf::from("/tmp"));
    base.join("UnifyChat").join("index")
}

fn downloads_dir() -> std::path::PathBuf {
    dirs_index().parent().unwrap_or(&dirs_index()).to_path_buf().join("cloud-files")
}

fn session_meta_from(id: &str) -> Result<SessionMeta, String> {
    app().store.get_session(id).ok_or_else(|| "会话不存在".to_string())
}

fn read_messages_of(s: &SessionMeta) -> Vec<unifychat_core::common::Message> {
    if let Some(p) = provider_by_id(s.provider) {
        return p.read_session(&s.native_id);
    }
    vec![]
}

#[tauri::command]
pub fn scan() -> Result<serde_json::Value, String> {
    let a = app();
    a.scanner.scan_once(&a.store);
    list_sessions(None)
}

#[tauri::command]
pub fn list_sessions(provider: Option<String>) -> Result<serde_json::Value, String> {
    let a = app();
    let sessions = a.store.list_sessions(provider.as_deref(), None, false)?;
    let status: Vec<unifychat_core::paths::Availability> = app().providers.iter().map(|p| p.detect()).collect();
    Ok(serde_json::json!({ "sessions": sessions, "providerStatus": status }))
}

#[tauri::command]
pub fn search(q: String) -> Result<Vec<SearchHit>, String> {
    app().store.search(&q, 50)
}

#[tauri::command]
pub fn get_session(id: String) -> Result<serde_json::Value, String> {
    let a = app();
    let s = session_meta_from(&id)?;
    let messages = read_messages_of(&s);
    let files = a.store.list_files(Some(&id))?;
    Ok(serde_json::json!({ "session": s, "messages": messages, "files": files }))
}

#[tauri::command]
pub fn resume(id: String) -> Result<resume::LaunchResult, String> {
    let s = session_meta_from(&id)?;
    let Some(p) = provider_by_id(s.provider) else { return Err("未知的工具来源".into()) };
    let Some(spec) = p.resume_spec(&s) else { return Err("该工具不支持跳回".into()) };
    if !spec.gui_only && !resume::check_command(&spec.exe) {
        return Err(format!("未找到命令 {}，请在设置中配置路径", spec.exe));
    }
    Ok(resume::launch(&spec))
}

#[tauri::command]
pub fn export_md(id: String) -> Result<serde_json::Value, String> {
    let s = session_meta_from(&id)?;
    let messages = read_messages_of(&s);
    let dir = dirs_index().parent().unwrap().join("exports");
    let path = migration::export_markdown(&s, &messages, &dir)?;
    Ok(serde_json::json!({ "ok": true, "path": path }))
}

#[tauri::command]
pub fn copy_context(id: String, app_handle: tauri::AppHandle) -> Result<serde_json::Value, String> {
    let s = session_meta_from(&id)?;
    let messages = read_messages_of(&s);
    let bundle = migration::build_context_bundle(&s, &messages);
    use tauri_plugin_clipboard_manager::ClipboardExt;
    app_handle.clipboard().write_text(bundle.clone()).map_err(|e| e.to_string())?;
    Ok(serde_json::json!({ "ok": true, "length": bundle.chars().count() }))
}

#[tauri::command]
pub fn inject(id: String, target: String, task: Option<String>) -> Result<resume::LaunchResult, String> {
    let s = session_meta_from(&id)?;
    let Some(src) = provider_by_id(s.provider) else { return Err("未知的工具来源".into()) };
    let messages = src.read_session(&s.native_id);
    let bundle = migration::build_context_bundle(&s, &messages);
    let Some(p) = provider_by_id(&target) else { return Err("目标工具不存在".into()) };
    let Some(spec) = p.inject_spec(&bundle, task.as_deref().unwrap_or(""), Some(&s)) else {
        return Err("目标工具不支持注入".into());
    };
    if !spec.gui_only && !resume::check_command(&spec.exe) {
        return Err(format!("未找到命令 {}，请在设置中配置路径", spec.exe));
    }
    Ok(resume::launch(&spec))
}

#[tauri::command]
pub fn cloud_decide(id: String, action: String) -> Result<serde_json::Value, String> {
    let a = app();
    let act: CloudAction = serde_json::from_str(&format!("\"{}\"", action)).map_err(|_| "无效的动作".to_string())?;
    let s = session_meta_from(&id)?;
    let messages = read_messages_of(&s);
    // 下载策略：WorkBuddy URL 直接抓取；SOLO → manual 引导
    let cloud = &a.cloud;
    let downloader = |sid: &str, url: Option<&str>, _partial: bool| -> Result<(), String> {
        let u = url.unwrap_or("");
        if u.contains("solo.trae.cn") || s.provider == "trae" {
            // SOLO 无公开 API：返回引导 URL
            return Err("__OPEN_MANUAL__".to_string());
        }
        cloud.download_workbuddy_urls(sid, &messages).map(|_| ())
    };
    let is_solo = {
        let _ = &messages;
        a.cloud.solo_manual_url(&messages).contains("solo.trae.cn")
    };
    match a.cloud.decide(&id, act, &downloader) {
        Ok(open) => Ok(serde_json::json!({ "ok": true, "openUrl": open })),
        Err(e) if e == "__OPEN_MANUAL__" => {
            let url = if is_solo { a.cloud.solo_manual_url(&messages) } else { String::new() };
            Ok(serde_json::json!({ "ok": true, "openUrl": if url.is_empty() { None } else { Some(url) } }))
        }
        Err(e) => Err(e),
    }
}

#[tauri::command]
pub fn list_files() -> Result<Vec<FileRecord>, String> {
    app().store.list_files(None)
}

#[tauri::command]
pub fn settings_get() -> Result<serde_json::Value, String> {
    let c = config();
    Ok(serde_json::json!({
        "traeKey": c.trae_key.as_ref().map(|_| "***已保存***").unwrap_or_default(),
        "cmdCodebuddy": c.cmd_codebuddy.clone().unwrap_or_default(),
        "cmdOpencode": c.cmd_opencode.clone().unwrap_or_default(),
        "cmdDsh": c.cmd_dsh.clone().unwrap_or_default(),
        "workbuddyCookie": c.workbuddy_cookie.as_ref().map(|_| "***已保存***").unwrap_or_default(),
    }))
}

#[tauri::command]
pub fn settings_set(
    traeKey: Option<String>,
    cmdCodebuddy: Option<String>,
    cmdOpencode: Option<String>,
    cmdDsh: Option<String>,
    workbuddyCookie: Option<String>,
) -> Result<serde_json::Value, String> {
    let mut c = config().clone();
    let keep = |cur: &Option<String>, new: Option<String>, sentinel: &str| {
        match new {
            Some(v) if v != sentinel && !v.is_empty() => Some(v),
            Some(_) => cur.clone(),
            None => cur.clone(),
        }
    };
    c.trae_key = keep(&c.trae_key, traeKey, "***已保存***");
    c.cmd_codebuddy = keep(&c.cmd_codebuddy, cmdCodebuddy, "");
    c.cmd_opencode = keep(&c.cmd_opencode, cmdOpencode, "");
    c.cmd_dsh = keep(&c.cmd_dsh, cmdDsh, "");
    c.workbuddy_cookie = keep(&c.workbuddy_cookie, workbuddyCookie, "***已保存***");
    set_config(c);
    Ok(serde_json::json!({ "ok": true }))
}

#[tauri::command]
pub fn provider_status() -> Result<Vec<unifychat_core::paths::Availability>, String> {
    Ok(app().providers.iter().map(|p| p.detect()).collect())
}

#[tauri::command]
pub fn open_external(url: String) -> Result<(), String> {
    open_with_system(&url)
}

#[tauri::command]
pub fn open_path(path: String) -> Result<(), String> {
    if std::path::Path::new(&path).exists() {
        open_with_system(&path)
    } else {
        Err("路径不存在".into())
    }
}

fn open_with_system(target: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd").args(["/c", "start", "", target]).spawn().map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(target).spawn().map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open").arg(target).spawn().map_err(|e| e.to_string())?;
        Ok(())
    }
}

// ===== CLI headless 自检模式（跨环境自动化验证用，不开 GUI）=====

/// 环境指纹：OS 版本 / WebView 运行时版本（决定 Liquid Glass 渲染效果）
fn os_fingerprint() -> serde_json::Value {
    let mut v = serde_json::json!({
        "family": std::env::consts::FAMILY,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
    });
    #[cfg(target_os = "windows")]
    {
        if let Ok(out) = std::process::Command::new("cmd").args(["/c", "ver"]).output() {
            v["osVersion"] = String::from_utf8_lossy(&out.stdout).trim().to_string().into();
        }
        // WebView2 运行时版本（回退渲染差异排查的关键指标）
        if let Ok(out) = std::process::Command::new("reg").args(["query",
            r"HKLM\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
            "/v", "pv"]).output() {
            let s = String::from_utf8_lossy(&out.stdout);
            if let Some(pv) = s.split_whitespace().last() {
                v["webview2"] = pv.to_string().into();
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = std::process::Command::new("sw_vers").output() {
            v["osVersion"] = String::from_utf8_lossy(&out.stdout).trim().to_string().into();
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(out) = std::process::Command::new("uname").arg("-r").output() {
            v["kernel"] = String::from_utf8_lossy(&out.stdout).trim().to_string().into();
        }
    }
    v
}

/// `--scan-json [--out <file>]`：headless 扫描并以 JSON 输出聚合结果与环境指纹
pub fn cli_scan_json(out_file: Option<&str>) -> i32 {
    let a = app();
    let _ = a.scanner.scan_once(&a.store);
    let sessions = a.store.list_sessions(None, None, false).unwrap_or_default();
    let status: Vec<unifychat_core::paths::Availability> =
        a.providers.iter().map(|p| p.detect()).collect();
    let total_msgs: usize = sessions.iter().map(|s| s.message_count).sum();
    let doc = serde_json::json!({
        "app": "unifychat",
        "version": env!("CARGO_PKG_VERSION"),
        "env": os_fingerprint(),
        "indexDir": dirs_index().display().to_string(),
        "providers": status,
        "sessionCount": sessions.len(),
        "totalMessages": total_msgs,
        "sessions": sessions,
    });
    let text = serde_json::to_string_pretty(&doc).unwrap_or_default();
    println!("{text}");
    if let Some(f) = out_file {
        match std::fs::write(f, &text) {
            Ok(_) => eprintln!("已写入 {f}"),
            Err(e) => { eprintln!("写文件失败 {f}: {e}"); return 2; }
        }
    }
    0
}

/// `--export <dir>`：全部会话导出 Markdown（headless，配合自检脚本用）
pub fn cli_export(dir: Option<&String>) -> i32 {
    let Some(dir) = dir else { eprintln!("用法: unifychat --export <目录>"); return 2 };
    let a = app();
    let _ = a.scanner.scan_once(&a.store);
    let sessions = a.store.list_sessions(None, None, false).unwrap_or_default();
    let target = std::path::PathBuf::from(dir);
    if let Err(e) = std::fs::create_dir_all(&target) {
        eprintln!("创建目录失败: {e}");
        return 2;
    }
    let mut ok = 0usize;
    let mut fail = 0usize;
    for s in &sessions {
        let msgs = read_messages_of(s);
        match migration::export_markdown(s, &msgs, &target) {
            Ok(_) => ok += 1,
            Err(e) => { eprintln!("导出 {} 失败: {e}", s.native_id); fail += 1; }
        }
    }
    println!("导出完成: {ok} 成功, {fail} 失败 → {}", target.display());
    if fail > 0 { 1 } else { 0 }
}

// 静默未使用告警
#[allow(dead_code)]
fn _t(m: Mutex<()>) {}

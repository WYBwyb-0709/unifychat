// Prevents additional console window on Windows in release
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;

fn main() {
    // 环境变量覆盖（开发/测试）
    commands::init_config_from_env();
    // CLI headless 自检模式（跨环境自动化验证，不走 GUI）
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--scan-json") {
        let out = args.iter().position(|a| a == "--out").and_then(|p| args.get(p + 1)).map(String::as_str);
        std::process::exit(commands::cli_scan_json(out));
    }
    if let Some(pos) = args.iter().position(|a| a == "--export") {
        std::process::exit(commands::cli_export(args.get(pos + 1)));
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .invoke_handler(tauri::generate_handler![
            commands::scan,
            commands::list_sessions,
            commands::search,
            commands::get_session,
            commands::resume,
            commands::export_md,
            commands::copy_context,
            commands::inject,
            commands::cloud_decide,
            commands::list_files,
            commands::settings_get,
            commands::settings_set,
            commands::provider_status,
            commands::open_external,
            commands::open_path,
        ])
        .run(tauri::generate_context!())
        .expect("UnifyChat 启动失败");
}
// touch: force rebuild 1795518569

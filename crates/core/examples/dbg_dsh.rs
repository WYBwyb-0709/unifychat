fn main() {
    use unifychat_core::providers::{provider_by_id, DSH};
    let mut cfg = unifychat_core::config().clone();
    cfg.path_overrides.insert("dsh".into(), "/workspace/unifychat-rs/fixtures/dsh".into());
    unifychat_core::set_config(cfg);
    let dsh = provider_by_id(DSH).unwrap();
    for s in dsh.list_sessions() {
        println!("{} | {} | {}", s.native_id, s.title, s.project_path);
    }
}

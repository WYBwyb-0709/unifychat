fn main() {
    use unifychat_core::providers::Provider;
    println!("=== OpenCode ===");
    let cb = unifychat_core::providers::opencode::OpenCodeProvider;
    let sessions = cb.list_sessions();
    println!("OpenCode list_sessions: {} 条", sessions.len());
    for s in &sessions {
        println!("  [{}] {} | project={} | msgs={} | updated={}", s.native_id, s.title, s.project_path, s.message_count, s.updated_at.unwrap_or(0));
    }
    if let Some(s) = sessions.first() {
        let msgs = cb.read_session(&s.native_id);
        println!("read_session: {} 条消息", msgs.len());
        for m in msgs.iter().take(2) {
            let preview: String = m.text.chars().take(60).collect();
            println!("  #{} {:?}: {}", m.seq, m.role, preview);
        }
        let spec = cb.resume_spec(s).unwrap();
        println!("resume: {} {:?}", spec.exe, spec.args);
    }

    println!("=== WorkBuddy（真实 ~/.codebuddy）===");
    let cbc = unifychat_core::providers::codebuddy::WorkBuddyProvider;
    let cs = cbc.list_sessions();
    println!("WorkBuddy list_sessions: {} 条", cs.len());
    for s in cs.iter().take(5) {
        println!("  [{}] {} | project={} | msgs={}", s.native_id, s.title, s.project_path, s.message_count);
    }
    if let Some(s) = cs.iter().max_by_key(|s| s.message_count) {
        let msgs = cbc.read_session(&s.native_id);
        println!("read_session({}): {} 条消息", s.native_id, msgs.len());
        for m in msgs.iter().take(2) {
            let preview: String = m.text.replace('\n', " ").chars().take(50).collect();
            println!("  #{} {:?}: {}", m.seq, m.role, preview);
        }
        let spec = cbc.resume_spec(s).unwrap();
        println!("resume: {} {:?}", spec.exe, spec.args);
    }

    println!("=== Trae（真实加密库 / UNIFY_TRAE_ROOTS + UNIFY_TRAE_KEY）===");
    let tr = unifychat_core::providers::trae::TraeProvider;
    let avail = tr.detect();
    println!("detect: available={} encrypted={} roots={:?}", avail.available, avail.encrypted, avail.roots);
    let ts = tr.list_sessions();
    println!("Trae list_sessions: {} 条", ts.len());
    for s in ts.iter().take(5) {
        println!("  [{}] {} | project={} | msgs={}", s.native_id, s.title, s.project_path, s.message_count);
    }
    if let Some(s) = ts.iter().max_by_key(|s| s.message_count) {
        if s.message_count > 0 {
            let msgs = tr.read_session(&s.native_id);
            println!("read_session({}): {} 条消息（SQLCipher 解密）", s.native_id, msgs.len());
            for m in msgs.iter().take(2) {
                let preview: String = m.text.replace('\n', " ").chars().take(50).collect();
                println!("  #{} {:?}: {}", m.seq, m.role, preview);
            }
        }
    }

    println!("=== DeepSeek Harness ===");
    let dsh = unifychat_core::providers::dsh::DshProvider;
    let ds = dsh.list_sessions();
    println!("DSH list_sessions: {} 条", ds.len());
    for s in &ds {
        println!("  [{}] {} | project={} | msgs={} | updated={}", s.native_id, s.title, s.project_path, s.message_count, s.updated_at.unwrap_or(0));
    }
    if let Some(s) = ds.iter().find(|s| s.message_count > 0) {
        let msgs = dsh.read_session(&s.native_id);
        println!("read_session: {} 条消息", msgs.len());
        for m in &msgs {
            let preview: String = m.text.replace('\n', " ").chars().take(60).collect();
            println!("  #{} {:?}: {}", m.seq, m.role, preview);
        }
        let spec = dsh.resume_spec(s).unwrap();
        println!("resume: {} {:?}", spec.exe, spec.args);
    }
}

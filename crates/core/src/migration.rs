//! 跨工具上下文迁移：ContextBundle（Markdown + front-matter）导出
use crate::common::Message;
use crate::providers::SessionMeta;
use std::path::Path;

/// 转义 YAML front-matter 中的特殊字符（简化：替换双引号与换行）
fn fm_escape(s: &str) -> String {
    s.replace('\\', "/").replace('"', "'").replace('\n', " ")
}

pub fn build_context_bundle(session: &SessionMeta, messages: &[Message]) -> String {
    let max_turns = 40usize;
    let msgs: Vec<&Message> = messages.iter().filter(|m| !m.text.is_empty()).collect();
    let picked: Vec<&Message> = if msgs.len() > max_turns * 2 {
        let head = &msgs[..4];
        let tail_start = msgs.len() - (max_turns * 2 - 4);
        [head, &msgs[tail_start..]].concat()
    } else {
        msgs.iter().copied().collect()
    };

    let mut out = String::new();
    out.push_str("---\n");
    out.push_str(&format!("title: {}\n", fm_escape(&session.title)));
    out.push_str(&format!("source: {}\n", session.provider));
    out.push_str(&format!("project: {}\n", fm_escape(&session.project_path)));
    out.push_str(&format!("exported_at: {}\n", now_iso()));
    out.push_str("---\n\n");
    out.push_str(&format!("# {}\n\n", session.title));
    out.push_str(&format!("> 来源工具：{} ｜ 项目：{}\n\n", session.provider, if session.project_path.is_empty() { "N/A" } else { &session.project_path }));
    out.push_str("## 对话时间线（精简）\n\n");
    for m in &picked {
        let who = match m.role {
            crate::common::Role::User => "👤 用户",
            crate::common::Role::Assistant => "🤖 助手",
            _ => "🔧 工具",
        };
        out.push_str(&format!("### {}\n\n{}\n\n", who, m.text.trim()));
    }
    out
}

fn now_iso() -> String {
    // 简化 ISO 时间：epoch 秒（避免引入 chrono）
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| format!("epoch/{}", d.as_secs()))
        .unwrap_or_default()
}

/// 导出 Markdown 到指定目录
pub fn export_markdown(session: &SessionMeta, messages: &[Message], out_dir: &Path) -> Result<String, String> {
    let bundle = build_context_bundle(session, messages);
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let safe: String = sanitize_filename(&session.title);
    let fp = out_dir.join(format!("{}-{}-{}.md", session.provider, safe, now_epoch_ms()));
    std::fs::write(&fp, &bundle).map_err(|e| e.to_string())?;
    Ok(fp.display().to_string())
}

fn sanitize_filename(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            _ => c,
        })
        .take(50)
        .collect()
}

fn now_epoch_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use crate::common::{Message, Role};
    use crate::providers::SessionMeta;

    #[test]
    fn bundle_structure() {
        let session = SessionMeta {
            id: "x".into(),
            provider: crate::providers::CODEBUDDY,
            native_id: "x".into(),
            project_path: "/p".into(),
            project_kind: crate::providers::PROJECT_WORKSPACE,
            project_name: None,
            title: "测试".into(),
            started_at: None,
            updated_at: None,
            message_count: 0,
            source: "local",
        };
        let messages = vec![
            Message { seq: 0, role: Role::User, ts: None, text: "你好".into(), blocks: vec![] },
            Message { seq: 1, role: Role::Assistant, ts: None, text: "你好！需要什么帮助？".into(), blocks: vec![] },
        ];
        let b = crate::migration::build_context_bundle(&session, &messages);
        assert!(b.starts_with("---"));
        assert!(b.contains("source: codebuddy"));
        assert!(b.contains("用户"));
        let dir = tempfile::tempdir().unwrap();
        let fp = crate::migration::export_markdown(&session, &messages, dir.path()).unwrap();
        assert!(std::path::Path::new(&fp).exists());
    }
}

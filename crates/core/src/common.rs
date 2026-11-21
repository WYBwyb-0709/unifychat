//! 消息规范化：把四种工具各自的私有格式映射为统一模型
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Role {
    User,
    Assistant,
    Tool,
    System,
}

impl Role {
    pub fn as_str(&self) -> &'static str {
        match self {
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::Tool => "tool",
            Role::System => "system",
        }
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Block {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<Value>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Message {
    pub seq: usize,
    pub role: Role,
    #[serde(default)]
    pub ts: Option<i64>,
    pub text: String,
    pub blocks: Vec<Block>,
}

impl Message {
    /// 按 role 字符串设置角色（"user"/"assistant"/"system"/"tool"/agent/bot 等）
    pub fn with_role_str(mut self, s: &str) -> Self {
        self.role = match s.to_lowercase().as_str() {
            "user" | "human" | "prompt" | "me" | "mine" => Role::User,
            "system" => Role::System,
            "tool" => Role::Tool,
            _ => Role::Assistant,
        };
        self
    }
}

#[derive(Debug, Clone)]
pub struct Normalized {
    pub role: Role,
    pub text: String,
    pub blocks: Vec<Block>,
    pub ts: Option<i64>,
}

/// 从 content（字符串 / blocks 数组 / 对象）提取文本与结构化 blocks
pub fn extract_content(content: &Value) -> (String, Vec<Block>) {
    let mut blocks = Vec::new();
    match content {
        Value::Null => (String::new(), blocks),
        Value::String(s) => {
            blocks.push(Block { kind: "text".into(), text: s.clone(), name: None, input: None });
            (s.clone(), blocks)
        }
        Value::Array(arr) => {
            let mut parts = Vec::new();
            for b in arr {
                match b {
                    Value::String(s) => {
                        blocks.push(Block { kind: "text".into(), text: s.clone(), name: None, input: None });
                        parts.push(s.clone());
                    }
                    Value::Object(o) => {
                        let btype = o.get("type").and_then(|v| v.as_str()).unwrap_or("");
                        let name = o.get("name").and_then(|v| v.as_str()).map(String::from);
                        if btype == "tool_use" || btype == "tool-call" || name.is_some() {
                            blocks.push(Block {
                                kind: "tool_use".into(),
                                text: String::new(),
                                name: Some(name.unwrap_or_else(|| "tool".into())),
                                input: o.get("input").cloned().or_else(|| o.get("args").cloned()),
                            });
                        } else if btype == "tool_result" || btype == "tool-result" {
                            let t = match o.get("content").or_else(|| o.get("output")) {
                                Some(Value::String(s)) => s.clone(),
                                Some(v) => v.to_string(),
                                None => String::new(),
                            };
                            blocks.push(Block { kind: "tool_result".into(), text: t, name: None, input: None });
                        } else if btype == "reasoning" || btype == "thinking" {
                            let t = o.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string();
                            blocks.push(Block { kind: "reasoning".into(), text: t, name: None, input: None });
                        } else if let Some(t) = o.get("text").and_then(|v| v.as_str()) {
                            blocks.push(Block { kind: "text".into(), text: t.to_string(), name: None, input: None });
                            parts.push(t.to_string());
                        } else {
                            blocks.push(Block { kind: "json".into(), text: String::new(), name: None, input: Some(b.clone()) });
                        }
                    }
                    _ => {}
                }
            }
            (parts.join("\n"), blocks)
        }
        Value::Object(o) => {
            if let Some(t) = o.get("text").and_then(|v| v.as_str()) {
                blocks.push(Block { kind: "text".into(), text: t.to_string(), name: None, input: None });
                (t.to_string(), blocks)
            } else {
                let s = serde_json::to_string(o).unwrap_or_default();
                blocks.push(Block { kind: "json".into(), text: String::new(), name: None, input: Some(content.clone()) });
                (chars_limit(&s, 4000), blocks)
            }
        }
        v => (v.to_string(), blocks),
    }
}

fn chars_limit(s: &str, n: usize) -> String { s.chars().take(n).collect() }

fn parse_ts(v: Option<&Value>) -> Option<i64> {
    let v = v?;
    if let Some(n) = v.as_i64() {
        return Some(n);
    }
    if let Some(n) = v.as_f64() {
        return Some(n as i64);
    }
    let s = v.as_str()?;
    if let Ok(t) = chrono_like_parse(s) {
        return Some(t);
    }
    s.parse::<i64>().ok()
}

/// 轻量 ISO8601 解析（"2026-11-15T10:00:00Z" → epoch ms），避免引入 chrono
pub fn chrono_like_parse(s: &str) -> Result<i64, ()> {
    let b = s.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' {
        return Err(());
    }
    let num = |a: usize, z: usize| -> Result<i64, ()> {
        s.get(a..z).ok_or(())?.parse::<i64>().map_err(|_| ())
    };
    let (y, mo, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (h, mi, sec) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    // 简化历法：Days from civil（Howard Hinnant 算法）
    let days = days_from_civil(y, mo, d);
    let secs = days * 86400 + h * 3600 + mi * 60 + sec;
    Ok(secs * 1000)
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// 宽松地从一条 JSON 记录推断角色与内容
pub fn normalize_line(obj: &Value) -> Option<Normalized> {
    if !obj.is_object() {
        return None;
    }
    let msg = obj.get("message").filter(|m| m.is_object()).unwrap_or(obj);
    let mtype = obj
        .get("type")
        .or_else(|| msg.get("type"))
        .or_else(|| obj.get("event"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_lowercase();
    let mut role = msg
        .get("role")
        .or_else(|| obj.get("role"))
        .or_else(|| obj.get("author"))
        .and_then(|v| v.as_str())
        .map(role_from_str);
    if role.is_none() {
        role = Some(if mtype.contains("user") || mtype.contains("prompt") || mtype.contains("human") {
            Role::User
        } else if mtype.contains("assistant") || mtype.contains("response") || mtype.contains("model") || mtype.contains("agent") {
            Role::Assistant
        } else if mtype.contains("system") {
            Role::System
        } else if mtype.contains("tool") {
            Role::Tool
        } else {
            Role::Assistant
        });
    }
    let content = msg
        .get("content")
        .or_else(|| obj.get("content"))
        .or_else(|| obj.get("text"));
    let (text, blocks) = extract_content(content.unwrap_or(&Value::Null));
    if text.is_empty() && blocks.is_empty() {
        return None;
    }
    Some(Normalized {
        role: role.unwrap(),
        text,
        blocks,
        ts: parse_ts(obj.get("timestamp").or_else(|| obj.get("time")).or_else(|| obj.get("created_at")).or_else(|| msg.get("timestamp"))),
    })
}

fn role_from_str(s: &str) -> Role {
    match s.to_lowercase().as_str() {
        "user" | "human" | "prompt" => Role::User,
        "assistant" | "model" | "agent" | "bot" => Role::Assistant,
        "system" => Role::System,
        _ => Role::Tool,
    }
}

pub fn title_from(text: &str, max: usize) -> String {
    let s: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = s.trim();
    if s.chars().count() > max {
        format!("{}…", s.chars().take(max).collect::<String>())
    } else if s.is_empty() {
        "（无标题）".into()
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn extract_blocks() {
        let v = json!([
            {"type": "text", "text": "好的"},
            {"type": "tool_use", "name": "create_file", "input": {"path": "x"}}
        ]);
        let (text, blocks) = extract_content(&v);
        assert_eq!(text, "好的");
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[1].name.as_deref(), Some("create_file"));
    }

    #[test]
    fn normalize_user_line() {
        let v = json!({"type": "user", "message": {"role": "user", "content": "你好"}, "timestamp": "2026-11-15T10:00:00Z"});
        let n = normalize_line(&v).unwrap();
        assert_eq!(n.role, Role::User);
        assert_eq!(n.text, "你好");
        assert!(n.ts.is_some());
    }
}

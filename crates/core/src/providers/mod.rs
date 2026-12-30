//! Provider 统一接口与四个工具适配器
pub mod codebuddy;
pub mod dsh;
pub mod opencode;
pub mod trae;

use crate::common::Message;
use serde::Serialize;

pub const CODEBUDDY: &str = "codebuddy"; // provider id 沿用历史存储值；展示名为 WorkBuddy
pub const TRAE: &str = "trae";
pub const DSH: &str = "dsh";
pub const OPENCODE: &str = "opencode";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionMeta {
    pub id: String, // "{provider}:{nativeId}"
    pub provider: &'static str,
    pub native_id: String,
    /// 工作区路径（kind=workspace 时有效）
    pub project_path: String,
    /// 项目概念类型：
    /// - "workspace": 本地开发工作区路径（Trae/OpenCode/DSH/WorkBuddy CLI——
    ///   会话与打开的文件夹绑定）
    /// - "project": 协作项目容器（WorkBuddy——项目是团队协作阵地上层，
    ///   承载名称/指令/连接器/专家/技能，任务(会话)从属于项目）
    pub project_kind: &'static str,
    /// 协作项目名（kind=project 时有效）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_name: Option<String>,
    pub title: String,
    pub started_at: Option<i64>,
    pub updated_at: Option<i64>,
    pub message_count: usize,
    pub source: &'static str, // local | cloud
}

pub const PROJECT_WORKSPACE: &str = "workspace";
pub const PROJECT_ORG: &str = "project";

#[derive(Debug, Clone, Serialize)]
pub struct LaunchSpec {
    pub exe: String,
    pub args: Vec<String>,
    pub cwd: Option<String>,
    pub needs_terminal: bool,
    #[serde(default)]
    pub gui_only: bool,
    #[serde(default)]
    pub session_title: Option<String>,
    /// headless 注入时通过 stdin 喂入的内容（上下文 + 任务）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stdin: Option<String>,
}

impl LaunchSpec {
    pub fn with_stdin(mut self, bundle: &str, task: &str) -> Self {
        self.stdin = Some(format!("{}\n\n请基于以上上下文继续：{}", bundle, task));
        self
    }
}

pub trait Provider: Send + Sync {
    fn id(&self) -> &'static str;
    fn label(&self) -> &'static str;
    fn detect(&self) -> crate::paths::Availability;
    fn list_sessions(&self) -> Vec<SessionMeta>;
    fn read_session(&self, native_id: &str) -> Vec<Message>;
    fn resume_spec(&self, meta: &SessionMeta) -> Option<LaunchSpec>;
    fn inject_spec(&self, bundle: &str, task: &str, meta: Option<&SessionMeta>) -> Option<LaunchSpec>;
}

/// 四个适配器的统一注册入口
pub fn all_providers() -> Vec<Box<dyn Provider>> {
    vec![
        Box::new(codebuddy::WorkBuddyProvider),
        Box::new(trae::TraeProvider),
        Box::new(dsh::DshProvider),
        Box::new(opencode::OpenCodeProvider),
    ]
}

pub fn provider_by_id(id: &str) -> Option<Box<dyn Provider>> {
    all_providers().into_iter().find(|p| p.id() == id)
}

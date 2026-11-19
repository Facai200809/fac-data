// shared/dto/chat.rs：三层会话模型（Project / Conversation / Message）的 IPC DTO。
// 字段与 ADR-006 数据模型及设计文档 §3.1 一致；
// tool_calls / tool_call_id / status / compacted_upto_seq 本期无写入来源，
// 为 ADR-008（master loop）与 ADR-009（上下文压缩）预留，避免后续改表。

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 项目出参
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDto {
    /// uuid 文本主键，应用层生成
    pub id: String,
    /// 展示名；创建时为空则取 path 末级目录名兜底
    pub name: String,
    /// workspace 文件夹绝对路径（全局唯一）
    pub path: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// 会话出参
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationDto {
    /// uuid 文本主键，应用层生成
    pub id: String,
    /// 所属项目 id
    pub project_id: String,
    /// 会话标题；创建时为空则默认"新对话"
    pub title: String,
    /// genai resolver 形式，如 "deepseek:deepseek-chat"；一期前端不可改，字段先行
    pub model: String,
    /// active | archived
    pub status: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// 消息出参
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageDto {
    /// uuid 文本主键，应用层生成
    pub id: String,
    /// 所属会话 id
    pub conversation_id: String,
    /// 会话内单调递增序号（分页游标）
    pub seq: i64,
    /// system | user | assistant | tool | summary
    pub role: String,
    /// 消息正文；允许空串（纯 tool_calls 消息）
    pub content: String,
    /// 模型发起的工具调用数组；user 消息恒为 null
    pub tool_calls: Option<Value>,
    /// role=tool 时对应的调用 id
    pub tool_call_id: Option<String>,
    /// assistant 思维链正文（m0004 落库）；None = 无 reasoning
    pub reasoning: Option<String>,
    /// complete | truncated（工具观察结果截断标记）
    pub status: String,
    /// 仅 role=summary：压缩检查点覆盖到的最大 seq（ADR-009 预留）
    pub compacted_upto_seq: Option<i64>,
    pub created_at: DateTime<Utc>,
}

// ---- IPC 入参 ----

/// 创建项目入参
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateProjectInput {
    /// workspace 文件夹绝对路径（服务端校验存在 + 唯一）
    pub path: String,
    /// 展示名；为空时服务端取 path 末级目录名兜底
    pub name: Option<String>,
}

/// 项目改名入参（path 与 workspace 绑定不可改——改 path 意味着换项目）
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProjectInput {
    pub id: String,
    pub name: String,
}

/// 创建会话入参
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateConversationInput {
    /// 所属项目 id
    pub project_id: String,
    /// 为空时默认"新对话"
    pub title: Option<String>,
}

/// 消息分页读取入参
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListMessagesInput {
    /// 目标会话 id
    pub conversation_id: String,
    /// 分页游标：只取 seq < before_seq 的消息；None 表示从最新往回取
    pub before_seq: Option<i64>,
    /// 默认 100，上限 500
    pub limit: Option<u32>,
}

/// 追加用户消息入参
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppendMessageInput {
    /// 目标会话 id
    pub conversation_id: String,
    /// 一期 IPC 仅接受 user（assistant/tool 由后续 master loop 旁路写入）
    pub content: String,
}

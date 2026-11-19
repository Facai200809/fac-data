// agent/message.rs：循环上下文消息模型 + genai 互转 + 历史重建（ADR-008 步骤 04）。
// 职责：循环与 provider 只认识本层类型（AgentMessage），不直接操作 genai 消息与 DTO；
//       genai 类型只出现在本文件与 provider.rs——genai 升级适配面收敛于两处。
// 约定：System 提示词不落库（每轮经 ChatRequest.system 注入，场景可变）；
//       Summary 预留 ADR-009（本期无写入来源）。

use sea_orm::DatabaseConnection;
use serde_json::Value;

use crate::shared::dto::react_loop::ToolCallDto;
use crate::shared::error::AppError;
use crate::store::service;

/// 工具调用（循环内存态；落库时序列化为 shared::dto::react_loop::ToolCallDto 形状 JSON）
#[derive(Debug, Clone)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub args: Value,
}

impl ToolCall {
    /// 转共享 DTO（落库 JSON 与事件负载共用形状）
    pub fn to_dto(&self) -> ToolCallDto {
        ToolCallDto {
            id: self.id.clone(),
            name: self.name.clone(),
            args: self.args.clone(),
        }
    }
}

/// 循环上下文消息（设计文档 §3.2 精简版）：
/// User / Assistant（content 允许空串）/ ToolResult 三类；
/// System 与修正提示词是循环控制面，不入列不落库（见 prompts.rs 与 loop_guard.rs）。
#[derive(Debug, Clone)]
pub enum AgentMessage {
    User(String),
    Assistant { content: String, tool_calls: Vec<ToolCall> },
    ToolResult { call_id: String, text: String },
}

impl AgentMessage {
    /// → genai 消息（provider 构造 ChatRequest.messages 用）：
    /// - User → user 角色文本消息
    /// - Assistant → 有 tool_calls 时为 assistant + ToolCall 内容分片（文本非空时前置 Text 分片）；
    ///   无 tool_calls 时为纯 assistant 文本
    /// - ToolResult → tool 角色（ToolResponse 关联 call_id）
    pub fn to_genai(&self) -> genai::chat::ChatMessage {
        use genai::chat::{ChatMessage, ContentPart, MessageContent, ToolResponse};
        match self {
            AgentMessage::User(text) => ChatMessage::user(text.clone()),
            AgentMessage::Assistant { content, tool_calls } => {
                if tool_calls.is_empty() {
                    ChatMessage::assistant(content.clone())
                } else {
                    let mut parts = Vec::with_capacity(tool_calls.len() + 1);
                    if !content.is_empty() {
                        parts.push(ContentPart::Text(content.clone()));
                    }
                    for call in tool_calls {
                        parts.push(ContentPart::ToolCall(genai::chat::ToolCall {
                            call_id: call.id.clone(),
                            fn_name: call.name.clone(),
                            fn_arguments: call.args.clone(),
                            thought_signatures: None,
                        }));
                    }
                    ChatMessage::assistant(MessageContent::from_parts(parts))
                }
            }
            AgentMessage::ToolResult { call_id, text } => {
                ChatMessage::from(ToolResponse::new(call_id.clone(), text.clone()))
            }
        }
    }

    /// genai 流式轮产物 → 上下文消息（provider 消费流后组装，run_loop 推入上下文）
    pub fn assistant_from_turn(text: String, tool_calls: Vec<ToolCall>) -> AgentMessage {
        AgentMessage::Assistant { content: text, tool_calls }
    }

    /// 上下文字符量统计（loop_guard 增量信号用）：文本长度 + 工具调用参数 JSON 长度
    pub fn char_len(&self) -> usize {
        match self {
            AgentMessage::User(text) => text.chars().count(),
            AgentMessage::Assistant { content, tool_calls } => {
                let calls: usize = tool_calls
                    .iter()
                    .map(|c| c.name.chars().count() + serde_json::to_string(&c.args).map(|s| s.chars().count()).unwrap_or(0))
                    .sum();
                content.chars().count() + calls
            }
            AgentMessage::ToolResult { text, .. } => text.chars().count(),
        }
    }
}

/// 历史库重建：store list_all 读回 → 按 role 投影。
/// - user → User；assistant → Assistant（解析 tool_calls JSON）；tool → ToolResult
/// - system / summary → 跳过（本期无写入来源；summary 检查点规则随 ADR-009 接入）
/// - tool_calls JSON 解析失败 → 跳过该数组（content 保留）并 warn，不炸载入
///   （历史数据是持久层事实，载入失败不应阻断会话继续）
pub async fn load_context(db: &DatabaseConnection, conversation_id: &str) -> Result<Vec<AgentMessage>, AppError> {
    let dtos = service::message::list_all(db, conversation_id).await?;
    let mut messages = Vec::with_capacity(dtos.len());
    for dto in dtos {
        match dto.role.as_str() {
            service::ROLE_USER => messages.push(AgentMessage::User(dto.content)),
            service::ROLE_ASSISTANT => {
                let tool_calls = match dto.tool_calls {
                    None => Vec::new(),
                    Some(Value::Array(items)) => parse_tool_calls(&items),
                    Some(_) => {
                        tracing::warn!(seq = dto.seq, "tool_calls 非数组，跳过该字段");
                        Vec::new()
                    }
                };
                messages.push(AgentMessage::Assistant { content: dto.content, tool_calls });
            }
            service::ROLE_TOOL => {
                let call_id = dto.tool_call_id.unwrap_or_default();
                if call_id.is_empty() {
                    tracing::warn!(seq = dto.seq, "tool 消息缺失 tool_call_id，跳过");
                    continue;
                }
                messages.push(AgentMessage::ToolResult { call_id, text: dto.content });
            }
            // system / summary：控制面不进上下文（summary 随 ADR-009 接入）
            _ => {}
        }
    }
    Ok(messages)
}

/// 解析 tool_calls JSON 数组项为 ToolCall（单条失败跳过并 warn，不炸载入）
fn parse_tool_calls(items: &[Value]) -> Vec<ToolCall> {
    items
        .iter()
        .filter_map(|item| match serde_json::from_value::<ToolCallDto>(item.clone()) {
            Ok(dto) => Some(ToolCall { id: dto.id, name: dto.name, args: dto.args }),
            Err(e) => {
                tracing::warn!("tool_calls 项解析失败，跳过: {e}");
                None
            }
        })
        .collect()
}

// shared/dto/agent.rs：智能体循环（ADR-008）的 IPC DTO 与事件协议。
// 职责：AgentEvent 事件协议（agent 产出 → app 经 Tauri event 推送 → 前端渲染）、
//       agent_send / llm_config IPC 的入出参；前端 types/agent.ts 为本文件的 TS 镜像。

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::chat::MessageDto;
use crate::shared::scene::Scene;

/// 工具调用信息（事件负载与 DTO 共用；tool_calls 落库 JSON 结构同此形状）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCallDto {
    pub id: String,
    pub name: String,
    pub args: Value,
}

/// 循环结束原因（serde 序列化为小写字符串：answer / stuck / cancelled / error）
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FinishReason {
    /// 正常产出最终答案
    Answer,
    /// 死循环兜底终止（连续修正无效）
    Stuck,
    /// 用户取消
    Cancelled,
    /// 执行期错误（模型调用失败等）
    Error,
}

/// 循环事件协议（ADR-008）：agent 产出 → app 经 Tauri event 推送 → 前端渲染。
/// tag = "type" 可辨识联合；终态唯一（LoopFinished，reason 覆盖 error 语义）。
/// rename_all 作用于变体名，rename_all_fields 作用于结构体变体的字段
/// （二者缺一前端将收到 snake_case 字段，types/agent.ts 镜像失配）。
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum AgentEvent {
    /// 循环启动（scene 为本次循环装配的场景）
    LoopStarted {
        conversation_id: String,
        scene: Scene,
    },
    /// 第 N 轮迭代开始
    LoopStep {
        conversation_id: String,
        step: u32,
    },
    /// assistant 文本流式增量（只流式文本，tool_calls 不流式）
    TokenDelta {
        conversation_id: String,
        delta: String,
    },
    /// assistant reasoning（思维链）流式增量：运行态呈现 + 轮次边界聚合落库（m0004）
    ReasoningDelta {
        conversation_id: String,
        delta: String,
    },
    /// 工具调用开始（前端进入"调用中"态）
    ToolCallStarted {
        conversation_id: String,
        call: ToolCallDto,
    },
    /// 工具调用完成（output_summary 为后端截断 200 字符的观察摘要）
    ToolCallFinished {
        conversation_id: String,
        call_id: String,
        output_summary: String,
    },
    /// 终态事件：reason=error 时 message 携带语义化错误（原 Error 变体并入此处，终态唯一）
    LoopFinished {
        conversation_id: String,
        reason: FinishReason,
        message: String,
    },
    /// 会话自动命名完成（首轮完整轮结束后的旁路产物；前端刷新侧边栏标题）
    ConversationRenamed {
        conversation_id: String,
        title: String,
    },
}

impl AgentEvent {
    /// 事件所属会话 id（app 层按会话隔离事件主题 agent://event/{conversation_id} 用）
    pub fn conversation_id(&self) -> &str {
        match self {
            AgentEvent::LoopStarted { conversation_id, .. }
            | AgentEvent::LoopStep { conversation_id, .. }
            | AgentEvent::TokenDelta { conversation_id, .. }
            | AgentEvent::ReasoningDelta { conversation_id, .. }
            | AgentEvent::ToolCallStarted { conversation_id, .. }
            | AgentEvent::ToolCallFinished { conversation_id, .. }
            | AgentEvent::LoopFinished { conversation_id, .. }
            | AgentEvent::ConversationRenamed { conversation_id, .. } => conversation_id,
        }
    }
}

/// agent_send 入参：scene 由前端三态切换携带（用户决策 3，会话表不动、循环零改动）；
/// model_id 由 prompt bar 模型选择控件携带（None 用默认模型，后端查表解析调用参数）
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSendInput {
    pub conversation_id: String,
    pub text: String,
    pub scene: Scene,
    /// 本次循环使用的模型（conf_model.id）；None 用 is_default 默认模型
    pub model_id: Option<String>,
}

/// agent_send 出参：用户消息已落库、循环已在后台启动（长任务走事件流，不阻塞 IPC）
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSendOutput {
    pub conversation_id: String,
    pub user_message: MessageDto,
}

/// 循环使用的有效模型配置（由指定的 conf_model + 其 conf_provider 组装；
/// 未指定时用 is_default 默认模型，无默认配置返回出厂默认。api_key 原样返回，禁止写入日志）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmConfigDto {
    /// genai 完整模型串（有命名空间为 "{namespace}::{model_name}"，否则裸模型名）
    pub model: String,
    /// 自定义端点；None 走 genai 默认解析
    pub base_url: Option<String>,
    /// API key；None 时 genai 走环境变量解析
    pub api_key: Option<String>,
    /// 模型上下文窗口（token 数），ADR-009 压缩阈值判定使用，本期仅存储
    pub context_window: u32,
    /// 采样温度；None 用模型默认
    pub temperature: Option<f32>,
    pub updated_at: DateTime<Utc>,
}

/// 服务商配置 DTO（conf_provider 行；apiKey 原样返回供设置页编辑，禁止写入日志）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderDto {
    pub id: String,
    pub name: String,
    /// genai 命名空间；None = 裸模型名
    pub namespace: Option<String>,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// 服务商保存入参：id = None 新建，Some 更新（不存在 NotFound）
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfProviderInput {
    pub id: Option<String>,
    pub name: String,
    pub namespace: Option<String>,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
}

/// 模型配置 DTO（conf_model 行）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelDto {
    pub id: String,
    pub provider_id: String,
    /// 模型名（不带命名空间前缀）
    pub model_name: String,
    pub context_window: u32,
    pub temperature: Option<f32>,
    /// 默认模型标记（全局唯一；prompt bar 初始选中值，发送可临时指定其他模型）
    pub is_default: bool,
    pub updated_at: DateTime<Utc>,
}

/// 模型保存入参：id = None 新建，Some 更新（不存在 NotFound）
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfModelInput {
    pub id: Option<String>,
    pub provider_id: String,
    pub model_name: String,
    pub context_window: Option<u32>,
    pub temperature: Option<f32>,
}

/// 可用模型列表拉取入参：model_hint 仅用于解析适配器与默认端点
/// （前端按所选服务商命名空间组装 "{namespace}::list"）；base_url / api_key
/// 携带设置页表单当前值直通（无需先保存配置即可拉取）。
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmModelsListInput {
    pub model_hint: String,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AgentEvent::conversation_id 对全部变体返回所属会话 id（app 按会话隔离事件主题）
    #[test]
    fn test_agent_event_conversation_id_extraction() {
        let events = [
            AgentEvent::LoopStarted { conversation_id: "c1".into(), scene: Scene::Ask },
            AgentEvent::LoopStep { conversation_id: "c2".into(), step: 1 },
            AgentEvent::TokenDelta { conversation_id: "c3".into(), delta: "d".into() },
            AgentEvent::ReasoningDelta { conversation_id: "c3r".into(), delta: "想".into() },
            AgentEvent::ToolCallStarted {
                conversation_id: "c4".into(),
                call: ToolCallDto { id: "t".into(), name: "n".into(), args: serde_json::json!({}) },
            },
            AgentEvent::ToolCallFinished { conversation_id: "c5".into(), call_id: "t".into(), output_summary: String::new() },
            AgentEvent::LoopFinished { conversation_id: "c6".into(), reason: FinishReason::Answer, message: String::new() },
            AgentEvent::ConversationRenamed { conversation_id: "c7".into(), title: "标题".into() },
        ];
        let ids: Vec<_> = events.iter().map(AgentEvent::conversation_id).collect();
        assert_eq!(ids, vec!["c1", "c2", "c3", "c3r", "c4", "c5", "c6", "c7"]);
    }

    /// AgentEvent 序列化：tag = "type" 可辨识联合（camelCase），与前端 types/agent.ts 对齐
    #[test]
    fn test_agent_event_serializes_with_type_tag() {
        let ev = AgentEvent::LoopStarted { conversation_id: "c1".into(), scene: Scene::Dashboard };
        let json = serde_json::to_value(&ev).expect("序列化");
        assert_eq!(json["type"], "loopStarted");
        assert_eq!(json["conversationId"], "c1");
        assert_eq!(json["scene"], "dashboard");

        let fin = AgentEvent::LoopFinished {
            conversation_id: "c1".into(),
            reason: FinishReason::Stuck,
            message: "终止".into(),
        };
        let json = serde_json::to_value(&fin).expect("序列化");
        assert_eq!(json["type"], "loopFinished");
        assert_eq!(json["reason"], "stuck");
    }
}

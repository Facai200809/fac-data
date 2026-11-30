// agent/provider.rs：genai 薄封装（ADR-008 步骤 05）。
// 职责：用户配置 → ChatRequest / ChatOptions / ServiceTarget，流式消费 → ChatTurn，
//       取消令牌可中断流等待。协议细节全部下沉 genai（不自建 Provider trait、不自写协议栈）；
//       本文件是协议层唯一汇口，genai 升级适配面收敛于此（与 message.rs 共两处）。

use futures::StreamExt;
use genai::chat::{
    ChatOptions, ChatRequest, ChatStreamEvent, StopReason, Tool as GenaiTool, ToolName,
};
use genai::resolver::{AuthData, Endpoint, ProviderConfig};
use genai::{Client, ServiceTarget};
use tokio_util::sync::CancellationToken;

use crate::agent::message::{AgentMessage, ToolCall};
use crate::shared::dto::react_loop::LlmConfigDto;
use crate::shared::error::AppError;
use crate::shared::tool::ToolDesc;

/// 一轮模型输出（流式聚合完成后的完整产物）
#[derive(Debug)]
pub struct ChatTurn {
    /// assistant 文本（可为空串：纯 tool_calls 轮）
    pub text: String,
    /// 本轮思维链正文（ReasoningChunk 聚合；随 assistant 消息落库，m0004）
    pub reasoning: String,
    pub tool_calls: Vec<ToolCall>,
    pub stop_reason: Option<StopReason>,
}

/// 单轮结果：Completed 正常聚合完成；Cancelled 用户取消（聚合文本保留供落库）
#[derive(Debug)]
pub enum TurnResult {
    Completed(ChatTurn),
    Cancelled { partial_text: String, partial_reasoning: String, partial_calls: Vec<ToolCall> },
}

/// genai 薄封装（每循环实例化一次；Client 内部自带连接管理）。
/// 无状态化：模型/温度/工具都按调用入参传入，同一实例可服务任意会话与场景。
pub struct LoopProvider {
    client: Client,
}

impl LoopProvider {
    /// 创建 provider（genai Client 构建失败归一为 AppError::Internal）
    pub fn new() -> Result<Self, AppError> {
        let client = Client::builder()
            .build()
            .map_err(|e| AppError::Internal(format!("模型客户端初始化失败: {e}")))?;
        Ok(LoopProvider { client })
    }

    /// 执行一轮流式对话（每轮循环调用一次）：
    /// 1) 模型与鉴权解析：先按 cfg.model（"provider:model" 形式）走 genai 默认解析
    ///    （环境变量），base_url / api_key 存在时覆写 target 的 endpoint / auth 直通——
    ///    不污染全局 Client 状态，多会话多配置天然隔离；本地 Ollama 零配置可用
    /// 2) 请求构造：system 每轮注入（场景可变不落库）+ messages + tools
    /// 3) ChatOptions：temperature 映射；开启内容与 tool_calls 捕获（End 事件聚合产物）
    /// 4) exec_chat_stream 消费：Chunk → on_delta + 累计；ReasoningChunk → on_reasoning
    ///    （思维链仅运行态呈现，不聚合不落库）；ToolCallChunk → 按 call_id 累计快照；
    ///    End → 组装 ChatTurn（tool_calls 补齐 call_id 序号兜底）；
    ///    Start / ThoughtSignatureChunk 忽略
    /// 5) 取消：流等待与 cancel.cancelled() select，取消时保留已聚合 partial
    #[allow(clippy::too_many_arguments)] // 参数均为轮次执行的自然输入，拆分反而引入结构噪音
    pub async fn chat_turn(
        &self,
        cfg: &LlmConfigDto,
        system: &str,
        messages: &[AgentMessage],
        tools: &[ToolDesc],
        on_delta: &(dyn Fn(&str) + Send + Sync),
        on_reasoning: &(dyn Fn(&str) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<TurnResult, AppError> {
        let target = self.resolve_target(cfg).await?;
        let mut req = ChatRequest::from_messages(messages.iter().map(AgentMessage::to_genai).collect())
            .with_system(system);
        if !tools.is_empty() {
            req = req.with_tools(tools.iter().map(to_genai_tool));
        }

        let mut options = ChatOptions::default().with_capture_content(true).with_capture_tool_calls(true);
        if let Some(t) = cfg.temperature {
            options = options.with_temperature(f64::from(t));
        }

        let res = self
            .client
            .exec_chat_stream(target, req, Some(&options))
            .await
            .map_err(|e| AppError::Internal(format!("模型调用失败: {e}")))?;

        let mut text = String::new();
        // 思维链聚合：随 ChatTurn 返回供落库（实时增量另经 on_reasoning 转发前端）
        let mut reasoning = String::new();
        // ToolCallChunk 携带该槽位的累积快照（fn_arguments 为未解析 JSON 字符串），
        // 仅作 End 无捕获时的兜底；正常路径以 End.captured_content 为准（参数已解析）
        let mut chunked_calls: Vec<ToolCall> = Vec::new();
        // ChatStream 非 Unpin（frame_tap 状态）：先 pin 再消费
        let stream = res.stream;
        tokio::pin!(stream);

        loop {
            let event = tokio::select! {
                biased;
                _ = cancel.cancelled() => {
                    return Ok(TurnResult::Cancelled {
                        partial_text: text,
                        partial_reasoning: reasoning,
                        partial_calls: chunked_calls,
                    });
                }
                event = stream.next() => match event {
                    Some(Ok(ev)) => ev,
                    Some(Err(e)) => return Err(AppError::Internal(format!("模型流读取失败: {e}"))),
                    None => {
                        return Err(AppError::Internal("模型流提前结束（未收到 End 事件）".to_string()));
                    }
                },
            };
            match event {
                ChatStreamEvent::Chunk(chunk) => {
                    on_delta(&chunk.content);
                    text.push_str(&chunk.content);
                }
                ChatStreamEvent::ReasoningChunk(chunk) => {
                    // 思维链增量：转发呈现（运行态渲染）+ 聚合落库
                    on_reasoning(&chunk.content);
                    reasoning.push_str(&chunk.content);
                }
                ChatStreamEvent::ToolCallChunk(tool_chunk) => {
                    let call = &tool_chunk.tool_call;
                    // 快照覆盖：同一 call_id 后到的分片携带更完整的累积内容
                    if let Some(existing) = chunked_calls.iter_mut().find(|c| c.id == call.call_id) {
                        existing.name = if call.fn_name.is_empty() { existing.name.clone() } else { call.fn_name.clone() };
                        existing.args = call.fn_arguments.clone();
                    } else {
                        chunked_calls.push(ToolCall {
                            id: call.call_id.clone(),
                            name: call.fn_name.clone(),
                            args: call.fn_arguments.clone(),
                        });
                    }
                }
                ChatStreamEvent::End(end) => {
                    let final_text = end
                        .captured_first_text()
                        .map(str::to_string)
                        .unwrap_or(text);
                    let calls = match end.captured_tool_calls() {
                        Some(calls) if !calls.is_empty() => {
                            calls.iter().enumerate().map(|(i, c)| to_tool_call(c, i)).collect()
                        }
                        _ => chunked_calls,
                    };
                    return Ok(TurnResult::Completed(ChatTurn {
                        text: final_text,
                        reasoning,
                        tool_calls: calls,
                        stop_reason: end.captured_stop_reason,
                    }));
                }
                // Start / ThoughtSignatureChunk：忽略
                _ => {}
            }
        }
    }

    /// 单轮非流式补全（会话自动命名等旁路小任务）：无工具、无流式回调，
    /// 返回模型首段文本（可能为空串）。复用 resolve_target 的端点/鉴权覆写逻辑。
    pub async fn complete_once(&self, cfg: &LlmConfigDto, system: &str, user_text: &str) -> Result<String, AppError> {
        let target = self.resolve_target(cfg).await?;
        let req = ChatRequest::from_messages(vec![AgentMessage::User(user_text.to_string()).to_genai()])
            .with_system(system);
        let options = ChatOptions::default().with_capture_content(true);
        let res = self
            .client
            .exec_chat(target, req, Some(&options))
            .await
            .map_err(|e| AppError::Internal(format!("模型调用失败: {e}")))?;
        Ok(res.first_text().unwrap_or_default().to_string())
    }

    /// 配置 → ServiceTarget：先走 genai 默认解析（环境变量），再按用户配置覆写
    /// endpoint（base_url）与 auth（api_key）。两者皆 None 时即默认解析结果。
    async fn resolve_target(&self, cfg: &LlmConfigDto) -> Result<ServiceTarget, AppError> {
        let mut target = self
            .client
            .resolve_service_target(cfg.model.as_str())
            .await
            .map_err(|e| AppError::Internal(format!("模型配置解析失败: {e}")))?;
        if let Some(url) = cfg.base_url.as_deref().map(str::trim)
            && !url.is_empty()
        {
            target.endpoint = Endpoint::from_owned(url.to_string());
        }
        if let Some(key) = cfg.api_key.as_deref().map(str::trim)
            && !key.is_empty()
        {
            target.auth = AuthData::from_single(key.to_string());
        }
        Ok(target)
    }

    /// 拉取服务商可用模型列表（设置页"获取可用模型"勾选用）：
    /// model_hint 仅用于适配器与默认端点解析（前端按预设命名空间组装 "{namespace}::list"，
    /// 其中 "list" 是占位名——命名空间解析只看前缀，不发生真实请求）；
    /// base_url / api_key 非空时覆写直通（沿用表单当前值，无需先保存配置）。
    pub async fn list_model_names(
        &self,
        model_hint: &str,
        base_url: Option<&str>,
        api_key: Option<&str>,
    ) -> Result<Vec<String>, AppError> {
        let mut target = self
            .client
            .resolve_service_target(model_hint)
            .await
            .map_err(|e| AppError::Internal(format!("服务商解析失败: {e}")))?;
        if let Some(url) = base_url.map(str::trim).filter(|s| !s.is_empty()) {
            target.endpoint = Endpoint::from_owned(url.to_string());
        }
        if let Some(key) = api_key.map(str::trim).filter(|s| !s.is_empty()) {
            target.auth = AuthData::from_single(key.to_string());
        }
        let adapter_kind = target.model.adapter_kind;
        let provider_config = ProviderConfig {
            endpoint: Some(target.endpoint),
            auth: Some(target.auth),
        };
        let mut names = self
            .client
            .all_model_names(adapter_kind, provider_config)
            .await
            .map_err(|e| AppError::Internal(format!("获取模型列表失败: {e}")))?;
        names.sort();
        names.dedup();
        Ok(names)
    }
}

/// shared::ToolDesc → genai Tool（字段天然对齐，ADR-007 铺垫）
fn to_genai_tool(desc: &ToolDesc) -> GenaiTool {
    GenaiTool {
        name: ToolName::Custom(desc.name.clone()),
        description: Some(desc.description.clone()),
        schema: Some(desc.parameters.clone()),
        custom_format: None,
        strict: None,
        config: None,
        cache_control: None,
        eager_input_streaming: None,
    }
}

/// genai ToolCall → 循环 ToolCall；call_id 缺失时用序号兜底（个别 provider 不回传 id）
fn to_tool_call(call: &genai::chat::ToolCall, index: usize) -> ToolCall {
    ToolCall {
        id: if call.call_id.is_empty() { format!("call_{index}") } else { call.call_id.clone() },
        name: call.fn_name.clone(),
        args: call.fn_arguments.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use genai::chat::{ToolCall as GenaiCall, ToolName};

    /// to_tool_call：正常 id 原样保留；空 id 用序号兜底
    #[test]
    fn test_to_tool_call_id_fallback() {
        let normal = GenaiCall {
            call_id: "call_abc".into(),
            fn_name: "preview_data".into(),
            fn_arguments: serde_json::json!({ "limit": 5 }),
            thought_signatures: None,
        };
        let tc = to_tool_call(&normal, 0);
        assert_eq!(tc.id, "call_abc");
        assert_eq!(tc.name, "preview_data");
        assert_eq!(tc.args, serde_json::json!({ "limit": 5 }));

        let no_id = GenaiCall {
            call_id: String::new(),
            fn_name: "query_data".into(),
            fn_arguments: serde_json::json!({}),
            thought_signatures: None,
        };
        let tc = to_tool_call(&no_id, 2);
        assert_eq!(tc.id, "call_2", "空 call_id 用序号兜底");
    }

    /// to_genai_tool：shared::ToolDesc → genai Tool 字段映射
    #[test]
    fn test_to_genai_tool_field_mapping() {
        let desc = ToolDesc {
            name: "describe_stats".into(),
            description: "描述统计".into(),
            parameters: serde_json::json!({ "type": "object", "required": ["path"] }),
        };
        let tool = to_genai_tool(&desc);
        assert!(matches!(tool.name, ToolName::Custom(n) if n == "describe_stats"));
        assert_eq!(tool.description.as_deref(), Some("描述统计"));
        assert_eq!(tool.schema, Some(serde_json::json!({ "type": "object", "required": ["path"] })));
    }
}

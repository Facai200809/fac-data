// agent/react_loop.rs：项目唯一 ReAct 主循环（ADR-008 步骤 07）。
// 职责：轮次推进、取消检查（轮次边界 + 流中断）、事件发射、工具执行、旁路持久化，
//       直到产出最终答案 / 兜底终止 / 取消 / 错误。三场景共用本循环，差异只在
//       工具集（registry 装配）与系统提示（prompts）——循环代码零场景分支。
// 约定：不 import tauri——事件出口为 Arc<dyn Fn(AgentEvent)> 回调，tauri emit 接线归 app。

use std::path::PathBuf;
use std::sync::Arc;

use sea_orm::DatabaseConnection;
use tokio_util::sync::CancellationToken;

use crate::agent::loop_guard::LoopGuard;
use crate::agent::message::{load_context, ToolCall};
use crate::agent::prompts::system_prompt;
use crate::agent::provider::{LoopProvider, TurnResult};
use crate::agent::registry::ToolRegistry;
use crate::data;
use crate::shared::dto::react_loop::{AgentEvent, FinishReason, ToolCallDto};
use crate::shared::error::AppError;
use crate::shared::scene::Scene;
use crate::shared::tool::{ToolContext, ToolOutput};
use crate::store::service;

/// 循环请求（用户消息已由 app 层先落库，run_loop 经 load_context 读到它）
pub struct LoopRequest {
    pub conversation_id: String,
    pub scene: Scene,
    /// 本次循环使用的模型（conf_model.id，prompt bar 携带）；None 用 is_default 默认模型
    pub model_id: Option<String>,
    /// 项目 workspace 绝对路径（工具执行上下文）
    pub workspace: PathBuf,
    /// 沙箱运行时根目录（app 层从 app_data_dir 解析后传入，ack 组使用）
    pub runtime_dir: PathBuf,
}

/// 循环依赖（app 组装注入；agent 不感知 tauri）
pub struct LoopDeps {
    pub db: DatabaseConnection,
    /// 事件出口：app 侧接 Tauri Emitter（agent://event/{conversation_id}）
    pub emit: Arc<dyn Fn(AgentEvent) + Send + Sync>,
    /// 取消令牌：app 层 agent_cancel 触发
    pub cancel: CancellationToken,
}

/// 执行主循环。正常返回 Ok(())；所有终态经 AgentEvent::LoopFinished 传达（含错误）。
/// 返回 Err 仅限循环自身的意外失败（如配置读取失败——此时也先 emit LoopFinished{error} 再返回）。
pub async fn run_loop(req: LoopRequest, deps: LoopDeps) -> Result<(), AppError> {
    let conversation_id = req.conversation_id.clone();

    // ── 装配：配置 / 工具集 / 历史 / provider / guard（任一失败 → emit error 后向上 Err）──
    let result: Result<(), AppError> = async {
        let cfg = service::config::get(&deps.db, req.model_id.as_deref()).await?;
        // extra 留空：MCP 真实接入另立计划（范围边界）
        let registry = ToolRegistry::build(req.scene, vec![])?;
        let mut messages = load_context(&deps.db, &conversation_id).await?;
        let ctx = ToolContext {
            workspace: req.workspace.clone(),
            runtime_dir: req.runtime_dir.clone(),
        };
        let provider = LoopProvider::new()?;
        let mut guard = LoopGuard::new();
        // 项目数据目录摘要（manifest 裁剪）注入系统提示词（ADR-011：省首轮 list 往返）
        let manifest_summary = data::locate(&req.workspace)
            .ok()
            .and_then(|layout| data::read_manifest(&layout).ok())
            .and_then(|manifest| crate::agent::prompts::manifest_summary(&manifest));
        let system = system_prompt(req.scene, manifest_summary.as_deref());
        (deps.emit)(AgentEvent::LoopStarted {
            conversation_id: conversation_id.clone(),
            scene: req.scene,
        });

        let mut step: u32 = 1;
        loop {
            // ── 取消边界 1：轮次入口（覆盖"工具执行完、下轮开始前"窗口）──
            if deps.cancel.is_cancelled() {
                finish(&deps, &conversation_id, FinishReason::Cancelled, "已取消");
                return Ok(());
            }

            // ── 死循环检测（每 20 轮；先查兜底再注入，检测命中即注入修正）──
            if let Some(prompt) = guard
                .should_detect(step)
                .then(|| guard.detect(&messages))
                .flatten()
            {
                if guard.should_terminate() {
                    let summary = recent_observe_summary(&messages);
                    finish(&deps, &conversation_id, FinishReason::Stuck, summary);
                    return Ok(());
                }
                // 修正提示词仅内存注入（控制面不落库，重建后由 guard 重新检测再注入）
                messages.push(crate::agent::message::AgentMessage::User(prompt.to_string()));
                guard.reset(&messages);
            }
            (deps.emit)(AgentEvent::LoopStep {
                conversation_id: conversation_id.clone(),
                step,
            });

            // ── 模型调用（流式；TokenDelta / ReasoningDelta 即时转发）──
            let cid = conversation_id.clone();
            let emit = deps.emit.clone();
            let emit_delta = move |d: &str| {
                emit(AgentEvent::TokenDelta { conversation_id: cid.clone(), delta: d.to_string() });
            };
            let cid = conversation_id.clone();
            let emit = deps.emit.clone();
            let emit_reasoning = move |d: &str| {
                emit(AgentEvent::ReasoningDelta { conversation_id: cid.clone(), delta: d.to_string() });
            };
            let turn = provider
                .chat_turn(
                    &cfg,
                    &system,
                    &messages,
                    &registry.descriptions(),
                    &emit_delta,
                    &emit_reasoning,
                    &deps.cancel,
                )
                .await?;
            match turn {
                // ── 取消边界 2：流中断（不等 End；已聚合 partial 保留落库防丢上下文）──
                TurnResult::Cancelled { partial_text, partial_reasoning, .. } => {
                    if !partial_text.is_empty() {
                        // 旁路落库：失败仅 warn，不改变取消路径
                        if let Err(e) = service::message::append_assistant_message(
                            &deps.db,
                            &conversation_id,
                            &partial_text,
                            None,
                            Some(partial_reasoning),
                        )
                        .await
                        {
                            tracing::warn!("取消路径 assistant 消息落库失败: {e}");
                        }
                    }
                    finish(&deps, &conversation_id, FinishReason::Cancelled, "已取消");
                    return Ok(());
                }
                // ── 终态：最终答案（无 tool_calls 的完整轮）──
                TurnResult::Completed(t) if t.tool_calls.is_empty() => {
                    if let Err(e) = service::message::append_assistant_message(
                        &deps.db,
                        &conversation_id,
                        &t.text,
                        None,
                        Some(t.reasoning),
                    )
                    .await
                    {
                        tracing::warn!("最终答案落库失败: {e}");
                    }
                    finish(&deps, &conversation_id, FinishReason::Answer, String::new());
                    return Ok(());
                }
                // ── ReAct 行动：assistant（含 tool_calls）落库并进上下文 → 逐个执行工具 → 观察落库 ──
                TurnResult::Completed(t) => {
                    let calls_json = serde_json::to_value(
                        t.tool_calls.iter().map(ToolCall::to_dto).collect::<Vec<ToolCallDto>>(),
                    )
                    .map_err(|e| AppError::Internal(format!("tool_calls 序列化失败: {e}")))?;
                    if let Err(e) = service::message::append_assistant_message(
                        &deps.db,
                        &conversation_id,
                        &t.text,
                        Some(calls_json),
                        Some(t.reasoning),
                    )
                    .await
                    {
                        tracing::warn!("assistant 消息落库失败: {e}");
                    }
                    // 上下文推进：assistant 轮（含 tool_calls）先行，观察结果随后——
                    // 保证下轮请求满足"tool result 必须紧跟对应 assistant tool_calls"的协议约束
                    messages.push(crate::agent::message::AgentMessage::assistant_from_turn(
                        t.text,
                        t.tool_calls.clone(),
                    ));

                    for call in t.tool_calls {
                        (deps.emit)(AgentEvent::ToolCallStarted {
                            conversation_id: conversation_id.clone(),
                            call: call.to_dto(),
                        });
                        // 单工具失败 → 错误文本作观察回传模型自纠，不炸循环（ADR-007 registry 语义）
                        let output = registry
                            .execute(&ctx, &call.name, call.args.clone())
                            .await
                            .unwrap_or_else(|e| ToolOutput::text_only(format!("工具执行失败: {e}")));
                        if let Err(e) =
                            service::message::append_tool_message(&deps.db, &conversation_id, &call.id, &output.text)
                                .await
                        {
                            // 落库失败仅告警（旁路语义）：那条消息不进下轮上下文重建，行为可接受
                            tracing::warn!("tool 观察落库失败: {e}");
                        }
                        (deps.emit)(AgentEvent::ToolCallFinished {
                            conversation_id: conversation_id.clone(),
                            call_id: call.id.clone(),
                            output_summary: summarize(&output.text),
                        });
                        // 观察结果进上下文（以内存态为准；落库失败不影响本轮循环语义）
                        messages.push(crate::agent::message::AgentMessage::ToolResult {
                            call_id: call.id,
                            text: output.text,
                        });
                    }
                    guard.observe(&messages);
                }
            }
            step += 1;
        }
    }
    .await;

    match result {
        Ok(()) => Ok(()),
        // 意外失败也以 LoopFinished{error} 收尾——终态事件是前端状态机的唯一依据
        Err(e) => {
            finish(&deps, &conversation_id, FinishReason::Error, e.to_string());
            Err(e)
        }
    }
}

/// 终态收尾：emit LoopFinished 后结束循环（所有路径的唯一出口）
fn finish(deps: &LoopDeps, conversation_id: &str, reason: FinishReason, message: impl Into<String>) {
    (deps.emit)(AgentEvent::LoopFinished {
        conversation_id: conversation_id.to_string(),
        reason,
        message: message.into(),
    });
}

/// 观察摘要（前端工具状态行展示用；200 字符截断，长文本不进事件流）
fn summarize(text: &str) -> String {
    match text.char_indices().nth(200) {
        Some((idx, _)) => format!("{}…", &text[..idx]),
        None => text.to_string(),
    }
}

/// stuck 兜底终止时提取最近若干条工具观察摘要——用户看到的是"模型已经做到哪一步"
fn recent_observe_summary(messages: &[crate::agent::message::AgentMessage]) -> String {
    use crate::agent::message::AgentMessage;
    let observes: Vec<&str> = messages
        .iter()
        .filter_map(|m| match m {
            AgentMessage::ToolResult { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    const RECENT: usize = 3;
    let start = observes.len().saturating_sub(RECENT);
    let joined = observes[start..]
        .iter()
        .map(|t| summarize(t))
        .collect::<Vec<_>>()
        .join("\n---\n");
    if joined.is_empty() {
        "连续多轮修正无效，任务已终止".to_string()
    } else {
        format!("连续多轮修正无效，任务已终止。最近的工具观察结果：\n{joined}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::message::AgentMessage as Msg;

    /// summarize：短文本原样；超 200 字符按字符边界截断加省略号
    #[test]
    fn test_summarize_truncates_at_char_boundary() {
        assert_eq!(summarize("短摘要"), "短摘要");

        let long = "汉".repeat(300); // 300 个中文字符
        let out = summarize(&long);
        assert_eq!(out.chars().count(), 201, "200 字符 + 省略号");
        assert!(out.ends_with('…'));
    }

    /// recent_observe_summary：取最近 3 条观察；无观察时给出兜底文案
    #[test]
    fn test_recent_observe_summary_takes_latest_three() {
        let messages = vec![
            Msg::User("q".into()),
            Msg::ToolResult { call_id: "c1".into(), text: "观察一".into() },
            Msg::ToolResult { call_id: "c2".into(), text: "观察二".into() },
            Msg::ToolResult { call_id: "c3".into(), text: "观察三".into() },
            Msg::ToolResult { call_id: "c4".into(), text: "观察四".into() },
        ];
        let out = recent_observe_summary(&messages);
        assert!(out.contains("观察二") && out.contains("观察三") && out.contains("观察四"));
        assert!(!out.contains("观察一"), "只保留最近 3 条");

        let empty = recent_observe_summary(&[Msg::User("q".into())]);
        assert_eq!(empty, "连续多轮修正无效，任务已终止");
    }
}

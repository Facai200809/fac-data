// agent/title.rs：会话自动命名（首轮完整轮结束后的旁路小任务）。
// 触发时机：app 层在 run_loop 终态后调用 auto_title。仅当会话标题仍为默认"新对话"时
// 执行——天然只在第一轮生效（命名成功即改写标题，后续轮次直接跳过），且本轮命名失败
// 时下一轮会自动重试。命名是旁路语义：任何失败仅 warn，不产生事件，不影响循环结果。

use std::sync::Arc;

use sea_orm::DatabaseConnection;

use crate::agent::provider::LoopProvider;
use crate::shared::dto::react_loop::AgentEvent;
use crate::shared::error::AppError;
use crate::store::service::{self, DEFAULT_CONVERSATION_TITLE};

/// 命名系统提示词：单轮非流式补全，直接产出标题本身
const TITLE_SYSTEM_PROMPT: &str = "你是会话命名助手。根据用户的首条消息为本次对话生成一个简洁准确的中文标题，直接输出标题本身：不超过 20 个字、不加引号或任何标点、不解释、不换行。";

/// 标题最大字符数（防模型不守约，超限按字符边界截断）
const TITLE_MAX_CHARS: usize = 20;
/// 送入命名模型的首条消息最大字符数（长消息截断即可表意）
const PROMPT_INPUT_MAX_CHARS: usize = 500;

/// 首轮结束后的自动命名入口：标题仍为默认值时，取首条用户消息经模型生成标题，
/// 落库并广播 ConversationRenamed。所有失败路径仅 warn（旁路语义）。
pub async fn auto_title(
    db: &DatabaseConnection,
    emit: &Arc<dyn Fn(AgentEvent) + Send + Sync>,
    conversation_id: &str,
    model_id: Option<&str>,
) {
    if let Err(e) = run_auto_title(db, emit, conversation_id, model_id).await {
        tracing::warn!("会话自动命名失败（跳过）: {e}");
    }
}

/// 自动命名主流程：默认标题守卫 → 首条用户消息 → 模型生成 → 清洗 → 落库 → 广播
async fn run_auto_title(
    db: &DatabaseConnection,
    emit: &Arc<dyn Fn(AgentEvent) + Send + Sync>,
    conversation_id: &str,
    model_id: Option<&str>,
) -> Result<(), AppError> {
    let conv = service::conversation::get(db, conversation_id).await?;
    if conv.title != DEFAULT_CONVERSATION_TITLE {
        return Ok(()); // 已有标题（含本轮已命名）：跳过
    }
    let Some(user_text) = service::message::first_user_text(db, conversation_id).await? else {
        return Ok(());
    };
    let cfg = service::config::get(db, model_id).await?;
    let provider = LoopProvider::new()?;
    let raw = provider
        .complete_once(&cfg, TITLE_SYSTEM_PROMPT, &truncate_chars(&user_text, PROMPT_INPUT_MAX_CHARS))
        .await?;
    let Some(title) = sanitize_title(&raw) else {
        tracing::warn!("会话自动命名产出为空，跳过");
        return Ok(());
    };
    service::conversation::rename(db, conversation_id, &title).await?;
    (emit)(AgentEvent::ConversationRenamed {
        conversation_id: conversation_id.to_string(),
        title,
    });
    Ok(())
}

/// 标题清洗：取首行、去首尾空白与包裹引号、超限截断；清洗后为空 → None
fn sanitize_title(raw: &str) -> Option<String> {
    let line = raw.lines().next().unwrap_or("").trim();
    let stripped = line.trim_matches(|c| matches!(c, '"' | '“' | '”' | '\'' | '‘' | '’'));
    let title = truncate_chars(stripped, TITLE_MAX_CHARS).trim().to_string();
    (!title.is_empty()).then_some(title)
}

/// 按字符数截断（UTF-8 字符边界安全）
fn truncate_chars(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// sanitize_title：取首行、剥包裹引号、截断超限标题、空产出返回 None
    #[test]
    fn test_sanitize_title_normalizes_model_output() {
        assert_eq!(sanitize_title(" 销售数据分析 "), Some("销售数据分析".to_string()));
        assert_eq!(sanitize_title("“月度销售趋势”\n多余内容"), Some("月度销售趋势".into()), "取首行并剥引号");
        assert_eq!(sanitize_title("\"带英文引号\""), Some("带英文引号".into()));

        let long = "标".repeat(30);
        let out = sanitize_title(&long).expect("长标题仍产出");
        assert_eq!(out.chars().count(), TITLE_MAX_CHARS, "超限按字符边界截断");

        assert_eq!(sanitize_title(""), None, "空产出应返回 None");
        assert_eq!(sanitize_title("   "), None, "纯空白应返回 None");
    }

    /// truncate_chars：多字节字符按字符数截断，不产生切半字符
    #[test]
    fn test_truncate_chars_safe_on_multibyte() {
        let s = format!("{}{}", "汉".repeat(10), "abc");
        assert_eq!(truncate_chars(&s, 10), "汉".repeat(10));
    }
}

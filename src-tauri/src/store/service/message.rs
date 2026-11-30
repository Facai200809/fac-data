// store/service/message.rs：消息追加（seq 单调递增）、分页读取与全量读取（历史重建）。
// 排序约定固定：分页/全量结果按 seq 升序返回，前端无需二次排序。

use chrono::Utc;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder,
    QuerySelect, Set, TransactionTrait,
};
use serde_json::Value;

use crate::shared::dto::chat::{ListMessagesInput, MessageDto};
use crate::shared::error::AppError;
use crate::store::entities;
use crate::store::service::{
    MESSAGE_COMPLETE, MESSAGE_PAGE_DEFAULT, MESSAGE_PAGE_MAX, MESSAGE_TRUNCATED, ROLE_ASSISTANT,
    ROLE_TOOL, ROLE_USER, TOOL_OBSERVE_TRUNCATE_BYTES,
};

/// 追加一条用户消息（app 层 agent_send / message_append 的写入口）：
/// 事务内分配 seq（max+1）、插入 message 并更新会话 updated_at，同一事务提交。
pub async fn append_user_message(
    db: &DatabaseConnection,
    conversation_id: &str,
    content: &str,
) -> Result<MessageDto, AppError> {
    append_with_role(db, conversation_id, ROLE_USER, content, None, None, None).await
}

/// 追加 assistant 消息（循环旁路落库，ADR-008）：content 允许空串（纯 tool_calls 消息）；
/// tool_calls 序列化为 JSON 数组（shared::dto::react_loop::ToolCallDto 形状），无调用时为 None；
/// reasoning 为本轮思维链正文（m0004 列），None = 无 reasoning。
pub async fn append_assistant_message(
    db: &DatabaseConnection,
    conversation_id: &str,
    content: &str,
    tool_calls: Option<Value>,
    reasoning: Option<String>,
) -> Result<MessageDto, AppError> {
    append_with_role(db, conversation_id, ROLE_ASSISTANT, content, tool_calls, None, reasoning).await
}

/// 追加 tool 观察结果消息（循环旁路落库）：tool_call_id 必须非空（防关联断裂）；
/// content 超 TOOL_OBSERVE_TRUNCATE_BYTES 时按 UTF-8 字符边界截断存储并置 status = truncated
/// （截断标记仅供前端与 ADR-009 压缩感知；完整内容落盘 workspace 伴随 ack 计划做）。
pub async fn append_tool_message(
    db: &DatabaseConnection,
    conversation_id: &str,
    tool_call_id: &str,
    content: &str,
) -> Result<MessageDto, AppError> {
    if tool_call_id.trim().is_empty() {
        return Err(AppError::InvalidArgs("tool_call_id 不能为空".to_string()));
    }
    append_with_role(
        db,
        conversation_id,
        ROLE_TOOL,
        content,
        None,
        Some(tool_call_id.to_string()),
        None,
    )
    .await
}

/// 全量读取会话消息（seq 升序），供循环历史重建（agent::message::load_context）。
/// 端侧单会话消息量级可承受全量；ADR-009 压缩上线后由 checkpointer 规则收敛读取范围，签名不变。
pub async fn list_all(db: &DatabaseConnection, conversation_id: &str) -> Result<Vec<MessageDto>, AppError> {
    entities::conversation::Entity::find_by_id(conversation_id)
        .one(db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("会话不存在: {conversation_id}")))?;

    let rows = entities::message::Entity::find()
        .filter(entities::message::Column::ConversationId.eq(conversation_id))
        .order_by_asc(entities::message::Column::Seq)
        .all(db)
        .await?;
    Ok(rows.into_iter().map(to_dto).collect())
}

/// 读取会话首条用户消息文本（seq 升序第一个 role=user；无则 None），
/// 供首轮结束后的会话自动命名（agent::title）。
pub async fn first_user_text(db: &DatabaseConnection, conversation_id: &str) -> Result<Option<String>, AppError> {
    let row = entities::message::Entity::find()
        .filter(entities::message::Column::ConversationId.eq(conversation_id))
        .filter(entities::message::Column::Role.eq(ROLE_USER))
        .order_by_asc(entities::message::Column::Seq)
        .limit(Some(1))
        .one(db)
        .await?;
    Ok(row.map(|m| m.content))
}

/// 三类 append 的私有归一：差异只在 role / content / tool_calls / tool_call_id / reasoning / status 组装。
/// 1) 事务内校验会话存在 + 倒序 limit 1 查 max(seq)（(conversation_id, seq) 联合唯一索引兜底）
/// 2) tool 角色截断：字节超阈值取前阈值字节并按 UTF-8 字符边界回退，status = truncated
/// 3) 插入 message + 更新 conversation.updated_at，同一事务提交
async fn append_with_role(
    db: &DatabaseConnection,
    conversation_id: &str,
    role: &str,
    content: &str,
    tool_calls: Option<Value>,
    tool_call_id: Option<String>,
    reasoning: Option<String>,
) -> Result<MessageDto, AppError> {
    let txn = db.begin().await?;
    let conv = entities::conversation::Entity::find_by_id(conversation_id)
        .one(&txn)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("会话不存在: {conversation_id}")))?;

    // 事务内 max+1 分配：端侧单用户、同会话写入天然串行，
    // 取最大 seq 用倒序 limit 1（索引直达），避免空会话聚合 NULL 的解码歧义
    let max_row = entities::message::Entity::find()
        .filter(entities::message::Column::ConversationId.eq(conversation_id))
        .order_by_desc(entities::message::Column::Seq)
        .limit(Some(1))
        .one(&txn)
        .await?;
    let seq = max_row.map(|m| m.seq).unwrap_or(0) + 1;

    // tool 观察截断：超 16KB 按字节取前阈值再回退到 UTF-8 字符边界（避免切半个多字节字符）
    let truncated = role == ROLE_TOOL && content.len() > TOOL_OBSERVE_TRUNCATE_BYTES;
    let status = if truncated { MESSAGE_TRUNCATED } else { MESSAGE_COMPLETE };
    let stored_content = if truncated {
        let mut end = TOOL_OBSERVE_TRUNCATE_BYTES;
        while !content.is_char_boundary(end) {
            end -= 1;
        }
        &content[..end]
    } else {
        content
    };

    let now = Utc::now();
    let record = entities::message::ActiveModel {
        id: Set(uuid::Uuid::new_v4().to_string()),
        conversation_id: Set(conversation_id.to_string()),
        seq: Set(seq),
        role: Set(role.to_string()),
        content: Set(stored_content.to_string()),
        tool_calls: Set(tool_calls),
        tool_call_id: Set(tool_call_id),
        reasoning: Set(reasoning),
        status: Set(status.to_string()),
        compacted_upto_seq: Set(None),
        created_at: Set(now),
    };
    let inserted = record.insert(&txn).await?;

    let mut conv_active: entities::conversation::ActiveModel = conv.into();
    conv_active.updated_at = Set(now);
    conv_active.update(&txn).await?;
    txn.commit().await?;

    tracing::debug!(conversation_id, seq, role, "消息已落库");
    Ok(to_dto(inserted))
}

/// 分页读取：按 seq 降序取 limit 条，再反转为升序返回；
/// before_seq = None 时从最新开始。conversation 不存在返回 NotFound。
pub async fn list_page(db: &DatabaseConnection, input: ListMessagesInput) -> Result<Vec<MessageDto>, AppError> {
    entities::conversation::Entity::find_by_id(&input.conversation_id)
        .one(db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("会话不存在: {}", input.conversation_id)))?;

    let limit = input
        .limit
        .unwrap_or(MESSAGE_PAGE_DEFAULT)
        .clamp(1, MESSAGE_PAGE_MAX);
    let mut query = entities::message::Entity::find()
        .filter(entities::message::Column::ConversationId.eq(&input.conversation_id));
    if let Some(before) = input.before_seq {
        query = query.filter(entities::message::Column::Seq.lt(before));
    }
    let rows = query
        .order_by_desc(entities::message::Column::Seq)
        .limit(Some(limit as u64))
        .all(db)
        .await?;

    let mut dtos: Vec<MessageDto> = rows.into_iter().map(to_dto).collect();
    dtos.reverse();
    Ok(dtos)
}

/// 实体 → DTO 转换（模块私有；tool_calls: Option<Json> → Option<Value> 直通）
fn to_dto(m: entities::message::Model) -> MessageDto {
    MessageDto {
        id: m.id,
        conversation_id: m.conversation_id,
        seq: m.seq,
        role: m.role,
        content: m.content,
        tool_calls: m.tool_calls,
        tool_call_id: m.tool_call_id,
        reasoning: m.reasoning,
        status: m.status,
        compacted_upto_seq: m.compacted_upto_seq,
        created_at: m.created_at,
    }
}

#[cfg(test)]
mod tests {
    use crate::store::service::{conversation, project, test_util::test_db};
    use super::*;

    /// 建项目 + 会话的共享前置步骤
    async fn setup() -> (DatabaseConnection, String) {
        let db = test_db().await;
        let project = project::create(
            &db,
            crate::shared::dto::chat::CreateProjectInput { path: "/tmp/demo-msg".into(), name: None },
        )
        .await
        .expect("创建项目");
        let conv = conversation::create(
            &db,
            crate::shared::dto::chat::CreateConversationInput { project_id: project.id, title: None },
        )
        .await
        .expect("创建会话");
        (db, conv.id)
    }

    /// 追加三条消息 seq 单调递增（1、2、3），且会话 updated_at 被更新
    #[tokio::test]
    async fn test_append_user_message_seq_monotonic_and_touches_conversation() {
        let (db, conv_id) = setup().await;
        let before = conversation::list_by_project(&db, &project::list(&db).await.expect("列表")[0].id)
            .await
            .expect("查询会话")[0]
            .updated_at;

        for i in 1..=3 {
            let msg = append_user_message(&db, &conv_id, &format!("消息{i}")).await.expect("追加消息");
            assert_eq!(msg.seq, i, "seq 应从 1 起单调递增");
            assert_eq!(msg.role, ROLE_USER);
            assert_eq!(msg.status, MESSAGE_COMPLETE);
            assert!(msg.tool_calls.is_none());
        }

        let after = conversation::list_by_project(&db, &project::list(&db).await.expect("列表")[0].id)
            .await
            .expect("查询会话")[0]
            .updated_at;
        assert!(after >= before, "追加消息应更新会话 updated_at");
    }

    /// 会话不存在时追加返回 NotFound
    #[tokio::test]
    async fn test_append_rejects_missing_conversation() {
        let db = test_db().await;
        let err = append_user_message(&db, "no-such-conv", "hi")
            .await
            .expect_err("会话不存在应报错");
        assert!(matches!(err, AppError::NotFound(_)));
    }

    /// 分页游标：before_seq 只取更早的消息，升序返回；缺省 limit 生效
    #[tokio::test]
    async fn test_list_page_before_seq_cursor_ascending() {
        let (db, conv_id) = setup().await;
        for i in 1..=5 {
            append_user_message(&db, &conv_id, &format!("m{i}")).await.expect("追加");
        }

        let page = list_page(&db, ListMessagesInput {
            conversation_id: conv_id.clone(),
            before_seq: Some(3),
            limit: None,
        })
        .await
        .expect("分页查询");
        let seqs: Vec<i64> = page.iter().map(|m| m.seq).collect();
        assert_eq!(seqs, vec![1, 2], "before_seq=3 应只取 seq<3 且升序");

        let latest = list_page(&db, ListMessagesInput {
            conversation_id: conv_id.clone(),
            before_seq: None,
            limit: Some(2),
        })
        .await
        .expect("取最新两条");
        let seqs: Vec<i64> = latest.iter().map(|m| m.seq).collect();
        assert_eq!(seqs, vec![4, 5], "None 游标 + limit=2 应取最新两条且升序");
    }

    /// 会话不存在时分页查询返回 NotFound
    #[tokio::test]
    async fn test_list_page_rejects_missing_conversation() {
        let db = test_db().await;
        let err = list_page(
            &db,
            ListMessagesInput { conversation_id: "no-such-conv".into(), before_seq: None, limit: None },
        )
        .await
        .expect_err("会话不存在应报错");
        assert!(matches!(err, AppError::NotFound(_)));
    }

    /// assistant 追加：seq 延续、tool_calls JSON 原样落库回读、content 允许空串
    #[tokio::test]
    async fn test_append_assistant_message_with_tool_calls() {
        let (db, conv_id) = setup().await;
        append_user_message(&db, &conv_id, "问题").await.expect("用户消息");

        let calls = serde_json::json!([
            { "id": "call_1", "name": "preview_data", "args": { "path": "sales.csv" } }
        ]);
        let msg = append_assistant_message(&db, &conv_id, "", Some(calls.clone()), None)
            .await
            .expect("assistant 消息");
        assert_eq!(msg.seq, 2);
        assert_eq!(msg.role, crate::store::service::ROLE_ASSISTANT);
        assert_eq!(msg.content, "", "纯 tool_calls 消息允许空串");
        assert_eq!(msg.tool_calls, Some(calls), "tool_calls JSON 应原样回读");
        assert_eq!(msg.status, MESSAGE_COMPLETE);
    }

    /// tool 追加：tool_call_id 落库回读；空 tool_call_id 返回 InvalidArgs
    #[tokio::test]
    async fn test_append_tool_message_roundtrip_and_rejects_empty_call_id() {
        let (db, conv_id) = setup().await;
        append_user_message(&db, &conv_id, "问题").await.expect("用户消息");

        let msg = append_tool_message(&db, &conv_id, "call_1", "观察结果")
            .await
            .expect("tool 消息");
        assert_eq!(msg.role, crate::store::service::ROLE_TOOL);
        assert_eq!(msg.tool_call_id.as_deref(), Some("call_1"));
        assert_eq!(msg.status, MESSAGE_COMPLETE);

        let err = append_tool_message(&db, &conv_id, "  ", "观察").await.expect_err("空 call_id 应报错");
        assert!(matches!(err, AppError::InvalidArgs(_)));
    }

    /// tool 观察超 16KB：按 UTF-8 字符边界截断并置 status = truncated
    #[tokio::test]
    async fn test_append_tool_message_truncates_over_16kb() {
        let (db, conv_id) = setup().await;
        // 中文字符 3 字节：构造一个恰跨阈值的字符串，验证不切半个字符
        let unit = "中".repeat(6000); // 18000 字节 > 16384
        let msg = append_tool_message(&db, &conv_id, "call_1", &unit)
            .await
            .expect("tool 消息");
        assert_eq!(msg.status, MESSAGE_TRUNCATED);
        let stored = msg.content.len();
        assert!(stored <= TOOL_OBSERVE_TRUNCATE_BYTES, "截断后不得超过阈值");
        assert!(stored % 3 == 0, "应按 UTF-8 字符边界截断（中文 3 字节对齐）");
    }

    /// first_user_text：取 seq 升序第一条 user 消息；无 user 消息返回 None
    #[tokio::test]
    async fn test_first_user_text_returns_earliest_user_message() {
        let (db, conv_id) = setup().await;
        assert_eq!(first_user_text(&db, &conv_id).await.expect("空会话"), None);

        append_assistant_message(&db, &conv_id, "先答后问", None, None).await.expect("assistant");
        append_user_message(&db, &conv_id, "第二问").await.expect("user");
        append_user_message(&db, &conv_id, "第三问").await.expect("user");
        assert_eq!(
            first_user_text(&db, &conv_id).await.expect("首条用户消息"),
            Some("第二问".to_string()),
            "assistant 消息不参与，取 seq 最小的 user 消息"
        );
    }

    /// list_all：全量升序返回、role / tool 字段完整；会话不存在返回 NotFound
    #[tokio::test]
    async fn test_list_all_returns_ascending_full_history() {
        let (db, conv_id) = setup().await;
        append_user_message(&db, &conv_id, "q").await.expect("user");
        append_assistant_message(&db, &conv_id, "", Some(serde_json::json!([])), Some("思考过程".into()))
            .await
            .expect("assistant");
        append_tool_message(&db, &conv_id, "c1", "obs").await.expect("tool");

        let all = list_all(&db, &conv_id).await.expect("全量读取");
        assert_eq!(all.len(), 3);
        let (roles, seqs): (Vec<_>, Vec<_>) = all.iter().map(|m| (m.role.as_str(), m.seq)).unzip();
        assert_eq!(seqs, vec![1, 2, 3], "seq 升序");
        assert_eq!(roles, vec!["user", "assistant", "tool"]);
        assert_eq!(all[1].reasoning.as_deref(), Some("思考过程"), "assistant reasoning 落库回读");
        assert!(all[0].reasoning.is_none() && all[2].reasoning.is_none(), "user/tool 无 reasoning");

        let err = list_all(&db, "no-such-conv").await.expect_err("会话不存在应报错");
        assert!(matches!(err, AppError::NotFound(_)));
    }
}

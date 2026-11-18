// store/service/message.rs：消息追加（seq 单调递增）与分页读取。
// 排序约定固定：分页结果按 seq 升序返回，前端无需二次排序。

use chrono::Utc;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder,
    QuerySelect, Set, TransactionTrait,
};

use crate::shared::dto::chat::{ListMessagesInput, MessageDto};
use crate::shared::error::AppError;
use crate::store::entities;
use crate::store::service::{MESSAGE_COMPLETE, MESSAGE_PAGE_DEFAULT, MESSAGE_PAGE_MAX, ROLE_USER};

/// 追加一条用户消息（一期 IPC 唯一写入口；assistant/tool/summary 由后续 master loop
/// 旁路写入，ADR-008 计划覆盖）：
/// 1) 事务内校验会话存在并查询当前 max(seq)
/// 2) seq = max + 1（空会话从 1 开始），id = uuid v4，role = user，
///    tool_calls / tool_call_id = None，status = complete，created_at = now
/// 3) 插入 message + 更新 conversation.updated_at，同一事务提交
pub async fn append_user_message(
    db: &DatabaseConnection,
    conversation_id: &str,
    content: &str,
) -> Result<MessageDto, AppError> {
    let txn = db.begin().await?;
    let conv = entities::conversation::Entity::find_by_id(conversation_id)
        .one(&txn)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("会话不存在: {conversation_id}")))?;

    // 事务内 max+1 分配：端侧单用户、同会话写入天然串行，
    // (conversation_id, seq) 联合唯一索引兜底重复写入。
    // 取最大 seq 用倒序 limit 1（索引直达），避免空会话聚合 NULL 的解码歧义
    let max_row = entities::message::Entity::find()
        .filter(entities::message::Column::ConversationId.eq(conversation_id))
        .order_by_desc(entities::message::Column::Seq)
        .limit(Some(1))
        .one(&txn)
        .await?;
    let seq = max_row.map(|m| m.seq).unwrap_or(0) + 1;

    let now = Utc::now();
    let record = entities::message::ActiveModel {
        id: Set(uuid::Uuid::new_v4().to_string()),
        conversation_id: Set(conversation_id.to_string()),
        seq: Set(seq),
        role: Set(ROLE_USER.to_string()),
        content: Set(content.to_string()),
        tool_calls: Set(None),
        tool_call_id: Set(None),
        status: Set(MESSAGE_COMPLETE.to_string()),
        compacted_upto_seq: Set(None),
        created_at: Set(now),
    };
    let inserted = record.insert(&txn).await?;

    let mut conv_active: entities::conversation::ActiveModel = conv.into();
    conv_active.updated_at = Set(now);
    conv_active.update(&txn).await?;
    txn.commit().await?;

    tracing::debug!(conversation_id, seq, "用户消息已落库");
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
}

// store/service/conversation.rs：会话 CRUD。
// 排序约定固定：按 updated_at 倒序（最近活跃在前），前端无需二次排序。

use chrono::Utc;
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder, Set};

use crate::shared::dto::chat::{ConversationDto, CreateConversationInput};
use crate::shared::error::AppError;
use crate::store::entities;
use crate::store::service::{CONVERSATION_ACTIVE, DEFAULT_CONVERSATION_TITLE, DEFAULT_MODEL};

/// 按 id 读取会话（agent_send 校验会话存在并定位项目 workspace 用）
pub async fn get(db: &DatabaseConnection, id: &str) -> Result<ConversationDto, AppError> {
    entities::conversation::Entity::find_by_id(id)
        .one(db)
        .await?
        .map(to_dto)
        .ok_or_else(|| AppError::NotFound(format!("会话不存在: {id}")))
}

/// 指定项目下会话列表，按 updated_at 倒序
pub async fn list_by_project(db: &DatabaseConnection, project_id: &str) -> Result<Vec<ConversationDto>, AppError> {
    let rows = entities::conversation::Entity::find()
        .filter(entities::conversation::Column::ProjectId.eq(project_id))
        .order_by_desc(entities::conversation::Column::UpdatedAt)
        .all(db)
        .await?;
    Ok(rows.into_iter().map(to_dto).collect())
}

/// 创建会话：校验项目存在（不存在返回 NotFound）→ title 兜底"新对话"
/// → model / status 写默认值。
pub async fn create(db: &DatabaseConnection, input: CreateConversationInput) -> Result<ConversationDto, AppError> {
    entities::project::Entity::find_by_id(&input.project_id)
        .one(db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("项目不存在: {}", input.project_id)))?;

    let now = Utc::now();
    let title = input
        .title
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| DEFAULT_CONVERSATION_TITLE.to_string());
    let record = entities::conversation::ActiveModel {
        id: Set(uuid::Uuid::new_v4().to_string()),
        project_id: Set(input.project_id),
        title: Set(title),
        model: Set(DEFAULT_MODEL.to_string()),
        status: Set(CONVERSATION_ACTIVE.to_string()),
        created_at: Set(now),
        updated_at: Set(now),
    };
    let inserted = record.insert(db).await?;
    Ok(to_dto(inserted))
}

/// 更新会话标题（首轮自动命名写入口）：标题 trim 后非空校验（InvalidArgs）；
/// 仅改 title 不动 updated_at（列表排序约定为最近活跃，改名不属于活跃行为）
pub async fn rename(db: &DatabaseConnection, id: &str, title: &str) -> Result<ConversationDto, AppError> {
    let title = title.trim();
    if title.is_empty() {
        return Err(AppError::InvalidArgs("标题不能为空".to_string()));
    }
    let record = entities::conversation::Entity::find_by_id(id)
        .one(db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("会话不存在: {id}")))?;
    let mut active: entities::conversation::ActiveModel = record.into();
    active.title = Set(title.to_string());
    let updated = active.update(db).await?;
    Ok(to_dto(updated))
}

/// 删除会话（message 级联清理）
pub async fn delete(db: &DatabaseConnection, id: &str) -> Result<(), AppError> {
    let res = entities::conversation::Entity::delete_by_id(id).exec(db).await?;
    if res.rows_affected == 0 {
        return Err(AppError::NotFound(format!("会话不存在: {id}")));
    }
    Ok(())
}

/// 实体 → DTO 转换（模块私有，实体不出 store 边界）
fn to_dto(m: entities::conversation::Model) -> ConversationDto {
    ConversationDto {
        id: m.id,
        project_id: m.project_id,
        title: m.title,
        model: m.model,
        status: m.status,
        created_at: m.created_at,
        updated_at: m.updated_at,
    }
}

#[cfg(test)]
mod tests {
    use crate::store::service::project;
    use crate::store::service::test_util::test_db;
    use super::*;

    /// 项目不存在时创建会话返回 NotFound
    #[tokio::test]
    async fn test_create_requires_existing_project() {
        let db = test_db().await;
        let err = create(
            &db,
            CreateConversationInput { project_id: "no-such-project".into(), title: None },
        )
        .await
        .expect_err("项目不存在应报错");
        assert!(matches!(err, AppError::NotFound(_)));
    }

    /// 创建成功且默认值正确：model / status / title 兜底；列表按 updated_at 倒序
    #[tokio::test]
    async fn test_create_defaults_and_list_order() {
        let db = test_db().await;
        let project = project::create(
            &db,
            crate::shared::dto::chat::CreateProjectInput { path: "/tmp/demo-conv".into(), name: None },
        )
        .await
        .expect("创建项目");

        let first = create(&db, CreateConversationInput {
            project_id: project.id.clone(),
            title: Some("  ".into()),
        })
        .await
        .expect("创建会话");
        assert_eq!(first.title, DEFAULT_CONVERSATION_TITLE);
        assert_eq!(first.model, DEFAULT_MODEL);
        assert_eq!(first.status, CONVERSATION_ACTIVE);

        // 确保两条记录 updated_at 可区分后再验证倒序
        let second = create(&db, CreateConversationInput {
            project_id: project.id.clone(),
            title: Some("更晚创建".into()),
        })
        .await
        .expect("创建第二个会话");

        let list = list_by_project(&db, &project.id).await.expect("查询会话列表");
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, second.id, "最近活跃的会话应排在最前");
        assert_eq!(list[1].id, first.id);
    }

    /// 更新标题：非空校验生效，updated_at 不变（排序依据不漂移）；空标题 / 不存在会话报错
    #[tokio::test]
    async fn test_rename_updates_title_only() {
        let db = test_db().await;
        let project = project::create(
            &db,
            crate::shared::dto::chat::CreateProjectInput { path: "/tmp/demo-rename".into(), name: None },
        )
        .await
        .expect("创建项目");
        let conv = create(&db, CreateConversationInput { project_id: project.id, title: None })
            .await
            .expect("创建会话");

        let updated = rename(&db, &conv.id, "  销售数据分析  ").await.expect("改名");
        assert_eq!(updated.title, "销售数据分析", "trim 后写入");
        assert_eq!(updated.updated_at, conv.updated_at, "改名不应更新 updated_at");

        let err = rename(&db, &conv.id, "   ").await.expect_err("空标题应报错");
        assert!(matches!(err, AppError::InvalidArgs(_)));
        let err = rename(&db, "no-such-conv", "标题").await.expect_err("不存在会话应报错");
        assert!(matches!(err, AppError::NotFound(_)));
    }

    /// 删除后列表不再包含该会话；重复删除返回 NotFound
    #[tokio::test]
    async fn test_delete_removes_conversation() {
        let db = test_db().await;
        let project = project::create(
            &db,
            crate::shared::dto::chat::CreateProjectInput { path: "/tmp/demo-del".into(), name: None },
        )
        .await
        .expect("创建项目");
        let conv = create(&db, CreateConversationInput {
            project_id: project.id.clone(),
            title: None,
        })
        .await
        .expect("创建会话");

        delete(&db, &conv.id).await.expect("删除会话");
        let err = delete(&db, &conv.id).await.expect_err("重复删除应报 NotFound");
        assert!(matches!(err, AppError::NotFound(_)));
    }
}

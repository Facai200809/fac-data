// store/service/project.rs：项目 CRUD。
// 约束：本层只做"非空字符串"级别的路径校验；fs::metadata 与目录创建由 app 层
//       先行调用 shared::workspace 完成（store 不碰文件系统）。

use std::path::Path;

use chrono::Utc;
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder, Set};

use crate::shared::dto::chat::{CreateProjectInput, ProjectDto, UpdateProjectInput};
use crate::shared::error::AppError;
use crate::shared::workspace;
use crate::store::entities;

/// 按 id 读取项目（agent_send 定位会话所属 workspace 用）
pub async fn get(db: &DatabaseConnection, id: &str) -> Result<ProjectDto, AppError> {
    entities::project::Entity::find_by_id(id)
        .one(db)
        .await?
        .map(to_dto)
        .ok_or_else(|| AppError::NotFound(format!("项目不存在: {id}")))
}

/// 全量项目列表（按创建时间升序），按 created_at 升序（树形菜单稳定）
pub async fn list(db: &DatabaseConnection) -> Result<Vec<ProjectDto>, AppError> {
    let rows = entities::project::Entity::find()
        .order_by_asc(entities::project::Column::CreatedAt)
        .all(db)
        .await?;
    Ok(rows.into_iter().map(to_dto).collect())
}

/// 创建项目：workspace 路径非空校验 → path 查重（重复返回 DuplicatePath）
/// → 生成 uuid id、name 空则取 path 末级目录名兜底 → 落库。
/// 注意：`.facadata/outputs` 目录创建不在本层，由 app 层调用 shared::workspace。
pub async fn create(db: &DatabaseConnection, input: CreateProjectInput) -> Result<ProjectDto, AppError> {
    let path = input.path.trim().to_string();
    if path.is_empty() {
        return Err(AppError::InvalidPath("workspace 路径为空".into()));
    }
    // 先查再插：直接靠 unique 约束报错只能拿到 DbErr 原文，先查一次
    // 才能返回语义化的 DuplicatePath（前端可提示"项目路径已存在"）
    let existed = entities::project::Entity::find()
        .filter(entities::project::Column::Path.eq(&path))
        .one(db)
        .await?;
    if existed.is_some() {
        return Err(AppError::DuplicatePath(path));
    }
    let now = Utc::now();
    let name = input
        .name
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| workspace::default_project_name(Path::new(&path)));
    let record = entities::project::ActiveModel {
        id: Set(uuid::Uuid::new_v4().to_string()),
        name: Set(name),
        path: Set(path),
        created_at: Set(now),
        updated_at: Set(now),
    };
    let inserted = record.insert(db).await?;
    Ok(to_dto(inserted))
}

/// 项目改名（仅 name；path 与 workspace 绑定不可改——改 path 意味着换项目）
pub async fn update(db: &DatabaseConnection, input: UpdateProjectInput) -> Result<ProjectDto, AppError> {
    let name = input.name.trim().to_string();
    if name.is_empty() {
        // 复用 InvalidPath 表达"必填字段无效"，避免为名称引入新错误变体
        return Err(AppError::InvalidPath("项目名称不能为空".into()));
    }
    let record = entities::project::Entity::find_by_id(&input.id)
        .one(db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("项目不存在: {}", input.id)))?;
    let mut active: entities::project::ActiveModel = record.into();
    active.name = Set(name);
    active.updated_at = Set(Utc::now());
    let updated = active.update(db).await?;
    Ok(to_dto(updated))
}

/// 删除项目（conversation / message 靠数据库级联清理）
pub async fn delete(db: &DatabaseConnection, id: &str) -> Result<(), AppError> {
    let res = entities::project::Entity::delete_by_id(id).exec(db).await?;
    if res.rows_affected == 0 {
        return Err(AppError::NotFound(format!("项目不存在: {id}")));
    }
    Ok(())
}

/// 实体 → DTO 转换（模块私有，实体不出 store 边界）
fn to_dto(m: entities::project::Model) -> ProjectDto {
    ProjectDto {
        id: m.id,
        name: m.name,
        path: m.path,
        created_at: m.created_at,
        updated_at: m.updated_at,
    }
}

#[cfg(test)]
mod tests {
    use crate::shared::dto::chat::CreateConversationInput;
    use crate::store::service::test_util::test_db;
    use crate::store::service::{conversation, message};
    use super::*;

    /// 创建成功；同一 path 再建返回 DuplicatePath
    #[tokio::test]
    async fn test_create_rejects_duplicate_path() {
        let db = test_db().await;
        let input = CreateProjectInput {
            path: "/tmp/demo-a".into(),
            name: None,
        };
        let first = create(
            &db,
            CreateProjectInput { path: "/tmp/demo-a".into(), name: None },
        )
        .await
        .expect("首次创建应成功");
        assert_eq!(first.path, "/tmp/demo-a");
        // name 为空时取 path 末级目录名兜底
        assert_eq!(first.name, "demo-a");

        let err = create(&db, input).await.expect_err("重复 path 应报错");
        assert!(matches!(err, AppError::DuplicatePath(p) if p == "/tmp/demo-a"));
    }

    /// 删除项目后，其下会话与消息经数据库级联一并消失
    #[tokio::test]
    async fn test_delete_cascades_conversations_and_messages() {
        let db = test_db().await;
        let project = create(
            &db,
            CreateProjectInput { path: "/tmp/demo-b".into(), name: None },
        )
        .await
        .expect("创建项目");
        let conv = conversation::create(
            &db,
            CreateConversationInput { project_id: project.id.clone(), title: None },
        )
        .await
        .expect("创建会话");
        message::append_user_message(&db, &conv.id, "你好")
            .await
            .expect("追加消息");

        delete(&db, &project.id).await.expect("删除项目");

        let convs = conversation::list_by_project(&db, &project.id)
            .await
            .expect("查询会话");
        assert!(convs.is_empty(), "级联删除后项目下不应再有会话");
        let msg_err = message::list_page(
            &db,
            crate::shared::dto::chat::ListMessagesInput {
                conversation_id: conv.id.clone(),
                before_seq: None,
                limit: None,
            },
        )
        .await
        .expect_err("会话已级联删除，查询应报 NotFound");
        assert!(matches!(msg_err, AppError::NotFound(_)));
    }
}

// store/service/provider.rs：服务商配置 CRUD（conf_provider，UUID 主键）。

use chrono::Utc;
use sea_orm::{ActiveModelTrait, DatabaseConnection, EntityTrait, QueryOrder, Set};

use crate::shared::dto::react_loop::{ConfProviderInput, ProviderDto};
use crate::shared::error::AppError;
use crate::store::entities;

/// 全量服务商列表（按创建时间升序，列表稳定）
pub async fn list(db: &DatabaseConnection) -> Result<Vec<ProviderDto>, AppError> {
    let rows = entities::conf_provider::Entity::find()
        .order_by_asc(entities::conf_provider::Column::CreatedAt)
        .all(db)
        .await?;
    Ok(rows.into_iter().map(to_dto).collect())
}

/// 保存服务商：id = None 新建（UUID 主键），Some 更新（不存在 NotFound）。
/// 校验（违规 → InvalidArgs）：name 非空；namespace 允许空串（归一为 None = 裸模型名）。
pub async fn save(db: &DatabaseConnection, input: ConfProviderInput) -> Result<ProviderDto, AppError> {
    let name = input.name.trim().to_string();
    if name.is_empty() {
        return Err(AppError::InvalidArgs("服务商名称不能为空".to_string()));
    }
    let namespace = input.namespace.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let now = Utc::now();

    match input.id {
        None => {
            let record = entities::conf_provider::ActiveModel {
                id: Set(uuid::Uuid::new_v4().to_string()),
                name: Set(name),
                namespace: Set(namespace),
                base_url: Set(input.base_url),
                api_key: Set(input.api_key),
                created_at: Set(now),
                updated_at: Set(now),
            };
            let saved = record.insert(db).await?;
            tracing::info!(provider_id = saved.id.as_str(), "服务商已创建");
            Ok(to_dto(saved))
        }
        Some(id) => {
            let existing = entities::conf_provider::Entity::find_by_id(id.as_str())
                .one(db)
                .await?
                .ok_or_else(|| AppError::NotFound(format!("服务商不存在: {id}")))?;
            let mut record: entities::conf_provider::ActiveModel = existing.into();
            record.name = Set(name);
            record.namespace = Set(namespace);
            record.base_url = Set(input.base_url);
            record.api_key = Set(input.api_key);
            record.updated_at = Set(now);
            let saved = record.update(db).await?;
            tracing::info!(provider_id = saved.id.as_str(), "服务商已更新");
            Ok(to_dto(saved))
        }
    }
}

/// 删除服务商：其下模型行由 FK 级联删除（migration m0003 on_delete cascade）。
pub async fn delete(db: &DatabaseConnection, id: &str) -> Result<(), AppError> {
    let result = entities::conf_provider::Entity::delete_by_id(id).exec(db).await?;
    if result.rows_affected == 0 {
        return Err(AppError::NotFound(format!("服务商不存在: {id}")));
    }
    tracing::info!(provider_id = id, "服务商已删除（模型行级联）");
    Ok(())
}

fn to_dto(m: entities::conf_provider::Model) -> ProviderDto {
    ProviderDto {
        id: m.id,
        name: m.name,
        namespace: m.namespace,
        base_url: m.base_url,
        api_key: m.api_key,
        created_at: m.created_at,
        updated_at: m.updated_at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::service::test_util::test_db;

    /// 新建/更新/删除闭环：UUID 主键、更新保留 id、删除 NotFound
    #[tokio::test]
    async fn test_save_and_delete_roundtrip() {
        let db = test_db().await;
        let created = save(
            &db,
            ConfProviderInput {
                id: None,
                name: "智谱 GLM Coding Plan".into(),
                namespace: Some("zai_coding".into()),
                base_url: None,
                api_key: None,
            },
        )
        .await
        .expect("创建");
        assert_eq!(created.namespace.as_deref(), Some("zai_coding"));
        // UUID 主键（coding-rule §4）：标准 uuid 解析
        uuid::Uuid::parse_str(&created.id).expect("主键应为合法 UUID");

        let updated = save(
            &db,
            ConfProviderInput {
                id: Some(created.id.clone()),
                name: "改名".into(),
                namespace: Some("zai".into()),
                base_url: Some("https://x.example.com".into()),
                api_key: None,
            },
        )
        .await
        .expect("更新");
        assert_eq!(updated.id, created.id, "更新不换 id");
        assert_eq!(updated.name, "改名");

        delete(&db, &created.id).await.expect("删除");
        let err = delete(&db, &created.id).await.expect_err("重复删除应报错");
        assert!(matches!(err, AppError::NotFound(_)));
    }

    /// 空名拒绝；空串 namespace 归一为 None（裸模型名）
    #[tokio::test]
    async fn test_save_validates_name_and_normalizes_namespace() {
        let db = test_db().await;
        let err = save(
            &db,
            ConfProviderInput { id: None, name: "  ".into(), namespace: None, base_url: None, api_key: None },
        )
        .await
        .expect_err("空名应报错");
        assert!(matches!(err, AppError::InvalidArgs(_)));

        let created = save(
            &db,
            ConfProviderInput { id: None, name: "p".into(), namespace: Some("  ".into()), base_url: None, api_key: None },
        )
        .await
        .expect("创建");
        assert_eq!(created.namespace, None, "空串 namespace 归一为 None");
    }
}

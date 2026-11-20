// store/service/model.rs：模型配置 CRUD 与默认标记切换（conf_model，UUID 主键，挂 conf_provider）。

use chrono::Utc;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder, Set,
    TransactionTrait,
};
use crate::shared::dto::react_loop::{ConfModelInput, ModelDto};
use crate::shared::error::AppError;
use crate::store::entities;
use crate::store::service::DEFAULT_CONTEXT_WINDOW;

/// 全量模型列表（按更新时间倒序，最近编辑的在前）
pub async fn list(db: &DatabaseConnection) -> Result<Vec<ModelDto>, AppError> {
    let rows = entities::conf_model::Entity::find()
        .order_by_desc(entities::conf_model::Column::UpdatedAt)
        .all(db)
        .await?;
    Ok(rows.into_iter().map(to_dto).collect())
}

/// 保存模型：id = None 新建（UUID 主键），Some 更新（不存在 NotFound）。
/// 校验（违规 → InvalidArgs）：model_name 非空；context_window > 0（None 取默认）；
/// temperature ∈ [0, 2]；provider 必须存在（NotFound，防悬挂引用）。
pub async fn save(db: &DatabaseConnection, input: ConfModelInput) -> Result<ModelDto, AppError> {
    let model_name = input.model_name.trim().to_string();
    if model_name.is_empty() {
        return Err(AppError::InvalidArgs("模型名不能为空".to_string()));
    }
    let context_window = input.context_window.unwrap_or(DEFAULT_CONTEXT_WINDOW);
    if context_window == 0 {
        return Err(AppError::InvalidArgs("context_window 必须 > 0".to_string()));
    }
    if let Some(t) = input.temperature
        && !(0.0..=2.0).contains(&t)
    {
        return Err(AppError::InvalidArgs(format!("temperature 必须在 [0, 2] 区间: {t}")));
    }
    // provider 存在性校验（FK 有约束但语义错误要在入口给出明确错误）
    entities::conf_provider::Entity::find_by_id(input.provider_id.as_str())
        .one(db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("服务商不存在: {}", input.provider_id)))?;

    let now = Utc::now();
    match input.id {
        None => {
            let record = entities::conf_model::ActiveModel {
                id: Set(uuid::Uuid::new_v4().to_string()),
                provider_id: Set(input.provider_id),
                model_name: Set(model_name),
                context_window: Set(i64::from(context_window)),
                temperature: Set(input.temperature),
                is_default: Set(false),
                updated_at: Set(now),
            };
            let saved = record.insert(db).await?;
            tracing::info!(model_id = saved.id.as_str(), "模型已创建");
            Ok(to_dto(saved))
        }
        Some(id) => {
            let existing = entities::conf_model::Entity::find_by_id(id.as_str())
                .one(db)
                .await?
                .ok_or_else(|| AppError::NotFound(format!("模型不存在: {id}")))?;
            let mut record: entities::conf_model::ActiveModel = existing.into();
            record.provider_id = Set(input.provider_id);
            record.model_name = Set(model_name);
            record.context_window = Set(i64::from(context_window));
            record.temperature = Set(input.temperature);
            record.updated_at = Set(now);
            let saved = record.update(db).await?;
            tracing::info!(model_id = saved.id.as_str(), "模型已更新");
            Ok(to_dto(saved))
        }
    }
}

/// 删除模型。
pub async fn delete(db: &DatabaseConnection, id: &str) -> Result<(), AppError> {
    let result = entities::conf_model::Entity::delete_by_id(id).exec(db).await?;
    if result.rows_affected == 0 {
        return Err(AppError::NotFound(format!("模型不存在: {id}")));
    }
    Ok(())
}

/// 设为默认模型（单选）：事务内先把全部 is_default 置 false，再置目标 true（不存在 NotFound）。
pub async fn set_default(db: &DatabaseConnection, id: &str) -> Result<(), AppError> {
    let txn = db.begin().await?;
    let target = entities::conf_model::Entity::find_by_id(id)
        .one(&txn)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("模型不存在: {id}")))?;
    let now = Utc::now();
    let all = entities::conf_model::Entity::find().all(&txn).await?;
    for m in all {
        if m.is_default {
            let mut record: entities::conf_model::ActiveModel = m.into();
            record.is_default = Set(false);
            record.update(&txn).await?;
        }
    }
    let mut record: entities::conf_model::ActiveModel = target.into();
    record.is_default = Set(true);
    record.updated_at = Set(now);
    record.update(&txn).await?;
    txn.commit().await?;
    Ok(())
}

/// 读取默认模型（无默认返回 None；出厂默认由 config::get 兜底）。
pub async fn get_default(db: &DatabaseConnection) -> Result<Option<ModelDto>, AppError> {
    entities::conf_model::Entity::find()
        .filter(entities::conf_model::Column::IsDefault.eq(true))
        .one(db)
        .await?
        .map(|m| Ok(to_dto(m)))
        .transpose()
}

fn to_dto(m: entities::conf_model::Model) -> ModelDto {
    ModelDto {
        id: m.id,
        provider_id: m.provider_id,
        model_name: m.model_name,
        context_window: u32::try_from(m.context_window).unwrap_or(0),
        temperature: m.temperature,
        is_default: m.is_default,
        updated_at: m.updated_at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::dto::react_loop::ConfProviderInput;
    use crate::store::service::provider;
    use crate::store::service::test_util::test_db;

    /// fixture：建一个 provider 返回其 id
    async fn fixture_provider(db: &DatabaseConnection) -> String {
        provider::save(
            db,
            ConfProviderInput {
                id: None,
                name: "智谱 GLM Coding Plan".into(),
                namespace: Some("zai_coding".into()),
                base_url: None,
                api_key: None,
            },
        )
        .await
        .expect("创建 provider")
        .id
    }

    /// 新建/更新/删除闭环 + UUID 主键
    #[tokio::test]
    async fn test_save_and_delete_roundtrip() {
        let db = test_db().await;
        let provider_id = fixture_provider(&db).await;
        let created = save(
            &db,
            ConfModelInput {
                id: None,
                provider_id: provider_id.clone(),
                model_name: "glm-5.3-flash".into(),
                context_window: Some(128_000),
                temperature: Some(0.7),
            },
        )
        .await
        .expect("创建");
        uuid::Uuid::parse_str(&created.id).expect("主键应为合法 UUID");
        assert!(!created.is_default, "新建默认非默认模型");

        let updated = save(
            &db,
            ConfModelInput {
                id: Some(created.id.clone()),
                provider_id,
                model_name: "glm-4.6".into(),
                context_window: None,
                temperature: None,
            },
        )
        .await
        .expect("更新");
        assert_eq!(updated.id, created.id);
        assert_eq!(updated.model_name, "glm-4.6");
        assert_eq!(updated.context_window, DEFAULT_CONTEXT_WINDOW, "None 取默认");

        delete(&db, &created.id).await.expect("删除");
        let err = delete(&db, &created.id).await.expect_err("重复删除应报错");
        assert!(matches!(err, AppError::NotFound(_)));
    }

    /// 默认单选：设第二个为默认后第一个自动取消
    #[tokio::test]
    async fn test_set_default_is_single_choice() {
        let db = test_db().await;
        let provider_id = fixture_provider(&db).await;
        let m1 = save(
            &db,
            ConfModelInput {
                id: None,
                provider_id: provider_id.clone(),
                model_name: "m1".into(),
                context_window: None,
                temperature: None,
            },
        )
        .await
        .expect("m1");
        let m2 = save(
            &db,
            ConfModelInput {
                id: None,
                provider_id,
                model_name: "m2".into(),
                context_window: None,
                temperature: None,
            },
        )
        .await
        .expect("m2");

        set_default(&db, &m1.id).await.expect("设 m1 默认");
        let default = get_default(&db).await.expect("读默认").expect("m1 应默认");
        assert_eq!(default.id, m1.id);

        set_default(&db, &m2.id).await.expect("切换默认 m2");
        let default = get_default(&db).await.expect("读默认").expect("m2 应默认");
        assert_eq!(default.id, m2.id, "切换后全局唯一默认");
        let all = list(&db).await.expect("列表");
        assert_eq!(all.iter().filter(|m| m.is_default).count(), 1);
    }

    /// provider 不存在 / 校验失败 → 明确错误
    #[tokio::test]
    async fn test_save_validates() {
        let db = test_db().await;
        let err = save(
            &db,
            ConfModelInput {
                id: None,
                provider_id: "no-such".into(),
                model_name: "m".into(),
                context_window: None,
                temperature: None,
            },
        )
        .await
        .expect_err("provider 不存在应报错");
        assert!(matches!(err, AppError::NotFound(_)));

        let provider_id = fixture_provider(&db).await;
        for input in [
            ConfModelInput {
                id: None,
                provider_id: provider_id.clone(),
                model_name: "  ".into(),
                context_window: None,
                temperature: None,
            },
            ConfModelInput {
                id: None,
                provider_id: provider_id.clone(),
                model_name: "m".into(),
                context_window: Some(0),
                temperature: None,
            },
            ConfModelInput {
                id: None,
                provider_id,
                model_name: "m".into(),
                context_window: None,
                temperature: Some(2.5),
            },
        ] {
            let err = save(&db, input).await.expect_err("非法入参应报错");
            assert!(matches!(err, AppError::InvalidArgs(_)));
        }
    }
}

// store/service/config.rs：循环使用的有效模型配置组装（读面）。
// 优先级：指定 model_id（prompt bar 逐次发送携带）> is_default 默认模型 > 出厂默认；
// conf_model + 其 conf_provider → LlmConfigDto（genai 完整模型串）。
// 写入面已拆分至 provider.rs / model.rs（conf_provider / conf_model 两表，一对多）。

use chrono::Utc;
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};

use crate::shared::dto::react_loop::LlmConfigDto;
use crate::shared::error::AppError;
use crate::store::entities;
use crate::store::service::{DEFAULT_CONTEXT_WINDOW, DEFAULT_MODEL};

/// 读取循环有效配置：model_id 指定模型（不存在 NotFound），None 用默认模型
/// （无默认返回出厂默认，不落库）；model = "{namespace}::{model_name}" 或裸模型名。
pub async fn get(db: &DatabaseConnection, model_id: Option<&str>) -> Result<LlmConfigDto, AppError> {
    let Some((model, provider)) = load_model_with_provider(db, model_id).await? else {
        return Ok(LlmConfigDto {
            model: DEFAULT_MODEL.to_string(),
            base_url: None,
            api_key: None,
            context_window: DEFAULT_CONTEXT_WINDOW,
            temperature: None,
            updated_at: Utc::now(),
        });
    };
    Ok(assemble(model, provider))
}

/// 按优先级装载 (conf_model, conf_provider)：Some(model_id) 精确查表（不存在 NotFound）；
/// None 走 is_default 默认行（无默认返回 None，由调用方兜底出厂默认）。
async fn load_model_with_provider(
    db: &DatabaseConnection,
    model_id: Option<&str>,
) -> Result<Option<(entities::conf_model::Model, Option<entities::conf_provider::Model>)>, AppError> {
    let model = match model_id {
        Some(id) => Some(
            entities::conf_model::Entity::find_by_id(id)
                .one(db)
                .await?
                .ok_or_else(|| AppError::NotFound(format!("模型不存在: {id}")))?,
        ),
        None => entities::conf_model::Entity::find()
            .filter(entities::conf_model::Column::IsDefault.eq(true))
            .one(db)
            .await?,
    };
    let Some(model) = model else {
        return Ok(None);
    };
    let provider = entities::conf_provider::Entity::find_by_id(model.provider_id.as_str())
        .one(db)
        .await?;
    Ok(Some((model, provider)))
}

/// 组装 LlmConfigDto：model = 命名空间前缀 + 模型名（genai "namespace::name" 格式，无命名空间用裸名），
/// base_url / api_key 取自 provider
fn assemble(
    model: entities::conf_model::Model,
    provider: Option<entities::conf_provider::Model>,
) -> LlmConfigDto {
    let full_model = provider
        .as_ref()
        .and_then(|p| p.namespace.as_deref())
        .map(|ns| format!("{ns}::{}", model.model_name))
        .unwrap_or_else(|| model.model_name.clone());
    LlmConfigDto {
        model: full_model,
        base_url: provider.as_ref().and_then(|p| p.base_url.clone()),
        api_key: provider.and_then(|p| p.api_key),
        context_window: u32::try_from(model.context_window).unwrap_or(0),
        temperature: model.temperature,
        updated_at: model.updated_at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::dto::react_loop::{ConfModelInput, ConfProviderInput};
    use crate::store::service::{model as model_service, provider as provider_service};
    use crate::store::service::test_util::test_db;

    /// 无默认配置时返回出厂默认（DEFAULT_MODEL / DEFAULT_CONTEXT_WINDOW），不落库
    #[tokio::test]
    async fn test_get_returns_default_when_no_active() {
        let db = test_db().await;
        let cfg = get(&db, None).await.expect("读取配置");
        assert_eq!(cfg.model, DEFAULT_MODEL);
        assert_eq!(cfg.context_window, DEFAULT_CONTEXT_WINDOW);
        assert!(cfg.base_url.is_none() && cfg.api_key.is_none() && cfg.temperature.is_none());
    }

    /// 指定 model_id 不存在 → NotFound
    #[tokio::test]
    async fn test_get_unknown_model_id_not_found() {
        let db = test_db().await;
        let err = get(&db, Some("no-such")).await.expect_err("不存在应报错");
        assert!(matches!(err, AppError::NotFound(_)));
    }

    /// 默认模型组装：model 带 genai 命名空间前缀，base_url / api_key 取自 provider
    #[tokio::test]
    async fn test_get_assembles_default_model_with_provider() {
        let db = test_db().await;
        let provider = provider_service::save(
            &db,
            ConfProviderInput {
                id: None,
                name: "智谱 GLM Coding Plan".into(),
                namespace: Some("zai_coding".into()),
                base_url: None,
                api_key: Some("key-zai-123".into()),
            },
        )
        .await
        .expect("创建 provider");
        let m = model_service::save(
            &db,
            ConfModelInput {
                id: None,
                provider_id: provider.id.clone(),
                model_name: "glm-5.3-flash".into(),
                context_window: Some(200_000),
                temperature: Some(0.6),
            },
        )
        .await
        .expect("创建 model");
        model_service::set_default(&db, &m.id).await.expect("设默认");

        let cfg = get(&db, None).await.expect("读取");
        assert_eq!(cfg.model, "zai_coding::glm-5.3-flash", "组装 genai 完整模型串");
        assert_eq!(cfg.api_key.as_deref(), Some("key-zai-123"), "key 取自 provider");
        assert_eq!(cfg.context_window, 200_000);
        assert_eq!(cfg.temperature, Some(0.6));
    }

    /// 指定 model_id 优先于默认模型；不存在 → NotFound
    #[tokio::test]
    async fn test_get_prefers_explicit_model_id() {
        let db = test_db().await;
        let provider = provider_service::save(
            &db,
            ConfProviderInput {
                id: None,
                name: "智谱".into(),
                namespace: Some("zai".into()),
                base_url: None,
                api_key: Some("key-1".into()),
            },
        )
        .await
        .expect("创建 provider");
        let m1 = model_service::save(
            &db,
            ConfModelInput {
                id: None,
                provider_id: provider.id.clone(),
                model_name: "glm-4.6".into(),
                context_window: None,
                temperature: None,
            },
        )
        .await
        .expect("创建 m1");
        let m2 = model_service::save(
            &db,
            ConfModelInput {
                id: None,
                provider_id: provider.id,
                model_name: "glm-5.3-flash".into(),
                context_window: None,
                temperature: None,
            },
        )
        .await
        .expect("创建 m2");
        model_service::set_default(&db, &m1.id).await.expect("m1 设默认");

        let cfg = get(&db, Some(&m2.id)).await.expect("指定 m2");
        assert_eq!(cfg.model, "zai::glm-5.3-flash", "显式 model_id 覆盖默认");

        let err = get(&db, Some("no-such")).await.expect_err("不存在应报错");
        assert!(matches!(err, AppError::NotFound(_)));
    }

    /// 无命名空间 provider：model 用裸模型名
    #[tokio::test]
    async fn test_get_bare_model_name_when_namespace_none() {
        let db = test_db().await;
        let provider = provider_service::save(
            &db,
            ConfProviderInput { id: None, name: "p".into(), namespace: None, base_url: None, api_key: None },
        )
        .await
        .expect("创建 provider");
        let m = model_service::save(
            &db,
            ConfModelInput {
                id: None,
                provider_id: provider.id,
                model_name: "qwen3:8b".into(),
                context_window: None,
                temperature: None,
            },
        )
        .await
        .expect("创建 model");
        model_service::set_default(&db, &m.id).await.expect("设默认");

        let cfg = get(&db, None).await.expect("读取");
        assert_eq!(cfg.model, "qwen3:8b");
        assert!(cfg.api_key.is_none());
    }
}

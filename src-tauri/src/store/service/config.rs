// store/service/config.rs：循环使用的有效模型配置组装（读面）。
// 激活的 conf_model + 其 conf_provider → LlmConfigDto（genai 完整模型串）；
// 无激活配置时返回出厂默认（DEFAULT_MODEL，不落库）。
// 写入面已拆分至 provider.rs / model.rs（conf_provider / conf_model 两表，一对多）。

use chrono::Utc;
use sea_orm::{DatabaseConnection, EntityTrait};

use crate::shared::dto::react_loop::LlmConfigDto;
use crate::shared::error::AppError;
use crate::store::entities;
use crate::store::service::{DEFAULT_CONTEXT_WINDOW, DEFAULT_MODEL, model as model_service};

/// 读取循环有效配置：激活模型 + 所属服务商组装
/// （model = "{namespace}::{model_name}" 或裸模型名）；无激活配置返回出厂默认，不落库。
pub async fn get(db: &DatabaseConnection) -> Result<LlmConfigDto, AppError> {
    let Some(model) = model_service::get_active(db).await? else {
        return Ok(LlmConfigDto {
            model: DEFAULT_MODEL.to_string(),
            base_url: None,
            api_key: None,
            context_window: DEFAULT_CONTEXT_WINDOW,
            temperature: None,
            updated_at: Utc::now(),
        });
    };

    let provider = entities::conf_provider::Entity::find_by_id(model.provider_id.as_str())
        .one(db)
        .await?;

    // model = 命名空间前缀 + 模型名（genai "namespace::name" 格式）；无命名空间用裸名
    let full_model = provider
        .as_ref()
        .and_then(|p| p.namespace.as_deref())
        .map(|ns| format!("{ns}::{}", model.model_name))
        .unwrap_or_else(|| model.model_name.clone());

    Ok(LlmConfigDto {
        model: full_model,
        base_url: provider.as_ref().and_then(|p| p.base_url.clone()),
        api_key: provider.and_then(|p| p.api_key),
        context_window: model.context_window,
        temperature: model.temperature,
        updated_at: model.updated_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::dto::react_loop::{ConfModelInput, ConfProviderInput};
    use crate::store::service::{model as model_service, provider as provider_service};
    use crate::store::service::test_util::test_db;

    /// 无激活配置时返回出厂默认（DEFAULT_MODEL / DEFAULT_CONTEXT_WINDOW），不落库
    #[tokio::test]
    async fn test_get_returns_default_when_no_active() {
        let db = test_db().await;
        let cfg = get(&db).await.expect("读取配置");
        assert_eq!(cfg.model, DEFAULT_MODEL);
        assert_eq!(cfg.context_window, DEFAULT_CONTEXT_WINDOW);
        assert!(cfg.base_url.is_none() && cfg.api_key.is_none() && cfg.temperature.is_none());
    }

    /// 激活模型后组装：model 带 genai 命名空间前缀，base_url / api_key 取自 provider
    #[tokio::test]
    async fn test_get_assembles_active_model_with_provider() {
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
        model_service::activate(&db, &m.id).await.expect("激活");

        let cfg = get(&db).await.expect("读取");
        assert_eq!(cfg.model, "zai_coding::glm-5.3-flash", "组装 genai 完整模型串");
        assert_eq!(cfg.api_key.as_deref(), Some("key-zai-123"), "key 取自 provider");
        assert_eq!(cfg.context_window, 200_000);
        assert_eq!(cfg.temperature, Some(0.6));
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
        model_service::activate(&db, &m.id).await.expect("激活");

        let cfg = get(&db).await.expect("读取");
        assert_eq!(cfg.model, "qwen3:8b");
        assert!(cfg.api_key.is_none());
    }
}

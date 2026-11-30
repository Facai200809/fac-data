// store/service/conf_kv.rs：通用 KV 读写门面（单行零散配置）。
// 职责：密钥盐等单值配置的 get/set（upsert）与 get_or_create_salt（幂等）。
// conf_kv 表主键语义为"键名"（配置机制表，非业务实体），出参为纯字符串，
// 不引入独立 DTO（无结构可镜像）。

use chrono::Utc;
use sea_orm::sea_query::OnConflict;
use sea_orm::{DatabaseConnection, EntityTrait, Set, TryInsertResult};

use crate::shared::crypto;
use crate::shared::error::AppError;
use crate::store::entities::conf_kv;

/// 盐的配置项键（常量，杜绝双写漂移；migration seed 与 service 共用）
pub const CREDENTIAL_SALT_KEY: &str = "credential_salt";

/// 读 KV：不存在返回 None（不静默兜底默认值，校验由调用方决定）
pub async fn get(db: &DatabaseConnection, key: &str) -> Result<Option<String>, AppError> {
    let row = conf_kv::Entity::find_by_id(key).one(db).await?;
    Ok(row.map(|m| m.value))
}

/// 写 KV（upsert：主键冲突时更新 value 与 updated_at）
pub async fn set(db: &DatabaseConnection, key: &str, value: &str) -> Result<(), AppError> {
    let row = conf_kv::ActiveModel {
        key: Set(key.to_string()),
        value: Set(value.to_string()),
        updated_at: Set(Utc::now()),
    };
    conf_kv::Entity::insert(row)
        .on_conflict(
            OnConflict::column(conf_kv::Column::Key)
                .update_column(conf_kv::Column::Value)
                .update_column(conf_kv::Column::UpdatedAt)
                .to_owned(),
        )
        .exec(db)
        .await?;
    Ok(())
}

/// 读盐，无则生成并落库（幂等）。盐一旦生成永不轮换内容：
/// 并发首启竞争由主键冲突兜底——插入冲突（do nothing）后重读返回既有盐，
/// 保证绝不覆盖 seed 盐（否则已加密凭证将无法解密）。
pub async fn get_or_create_salt(db: &DatabaseConnection) -> Result<String, AppError> {
    if let Some(salt) = get(db, CREDENTIAL_SALT_KEY).await? {
        return Ok(salt);
    }
    let row = conf_kv::ActiveModel {
        key: Set(CREDENTIAL_SALT_KEY.to_string()),
        value: Set(crypto::generate_salt()),
        updated_at: Set(Utc::now()),
    };
    let result = conf_kv::Entity::insert(row)
        .on_conflict(OnConflict::column(conf_kv::Column::Key).do_nothing().to_owned())
        .do_nothing()
        .exec(db)
        .await?;
    match result {
        TryInsertResult::Inserted(_) => {}
        // Empty / Conflicted：盐已存在（migration seed 或并发方先写），走重读返回
        TryInsertResult::Empty | TryInsertResult::Conflicted => {}
    }
    get(db, CREDENTIAL_SALT_KEY)
        .await?
        .ok_or_else(|| AppError::Internal("密钥盐写入后不可读（并发异常）".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::service::test_util::test_db;

    /// get/set：set 后 get 可读；重复 set 走 upsert 覆盖旧值
    #[tokio::test]
    async fn test_set_get_upsert_overwrites() {
        let db = test_db().await;
        assert!(get(&db, "feature_flag").await.expect("读缺失键").is_none());

        set(&db, "feature_flag", "v1").await.expect("首次写入");
        assert_eq!(get(&db, "feature_flag").await.expect("读 v1"), Some("v1".into()));

        set(&db, "feature_flag", "v2").await.expect("覆盖写入");
        assert_eq!(get(&db, "feature_flag").await.expect("读 v2"), Some("v2".into()));
    }

    /// get 不存在的键返回 None，不静默兜底默认值
    #[tokio::test]
    async fn test_get_missing_key_returns_none() {
        let db = test_db().await;
        assert!(get(&db, "no_such_key").await.expect("读缺失键").is_none());
    }

    /// get_or_create_salt：二次调用返回同值（幂等，盐永不轮换）
    #[tokio::test]
    async fn test_get_or_create_salt_idempotent() {
        let db = test_db().await;
        let s1 = get_or_create_salt(&db).await.expect("首次读盐");
        let s2 = get_or_create_salt(&db).await.expect("二次读盐");
        assert_eq!(s1, s2);
        assert_eq!(s1.len(), 32);
        assert!(s1.chars().all(|c| c.is_ascii_alphanumeric()));
    }

    /// migration seed：迁移执行后 credential_salt 行已存在（盐生命周期与库同寿）
    #[tokio::test]
    async fn test_migration_seeds_credential_salt() {
        let db = test_db().await;
        let seeded = get(&db, CREDENTIAL_SALT_KEY)
            .await
            .expect("读 seed 盐")
            .expect("seed 盐存在");
        assert_eq!(seeded.len(), 32);
        // get_or_create_salt 直接返回 seed 盐，不重新生成
        assert_eq!(get_or_create_salt(&db).await.expect("读盐"), seeded);
    }

    /// set 覆盖既有盐后 get_or_create_salt 返回覆盖值（set 是通用 upsert，
    /// 盐的"永不轮换"约束由调用方遵守，service 不做特判）
    #[tokio::test]
    async fn test_set_can_overwrite_then_salt_reads_new_value() {
        let db = test_db().await;
        set(&db, CREDENTIAL_SALT_KEY, "manual-salt").await.expect("覆盖");
        assert_eq!(get_or_create_salt(&db).await.expect("读盐"), "manual-salt");
    }
}

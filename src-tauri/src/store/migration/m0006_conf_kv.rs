// store/migration/m0006_conf_kv.rs：新增通用 KV 表 conf_kv 并 seed 密钥盐（ADR-011 §6）。
// 盐在 migration 执行时生成，生命周期与库同寿，永不轮换落库覆盖（轮换走显式重加密流程）；
// seed 带主键冲突跳过保证幂等。conf_kv 主键语义为键名，豁免 UUID 主键约定。

use sea_orm_migration::prelude::*;

use crate::shared::crypto;
use crate::store::service::conf_kv::CREDENTIAL_SALT_KEY;

/// 第六个迁移：conf_kv 表 + seed 密钥盐
#[derive(DeriveMigrationName)]
pub struct Migration;

#[derive(DeriveIden)]
enum ConfKv {
    Table,
    Key,
    Value,
    UpdatedAt,
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    // 签名与 trait 定义逐字对齐（&SchemaManager 嵌套生命周期省略，同 m0003）
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(ConfKv::Table)
                    .col(ColumnDef::new(ConfKv::Key).string().not_null().primary_key())
                    .col(ColumnDef::new(ConfKv::Value).string().not_null())
                    .col(ColumnDef::new(ConfKv::UpdatedAt).timestamp_with_time_zone().not_null())
                    .to_owned(),
            )
            .await?;

        // seed 密钥盐：migration 执行时生成（随机 32 位，shared::crypto）；冲突跳过保证幂等
        let insert = Query::insert()
            .into_table(ConfKv::Table)
            .columns([ConfKv::Key, ConfKv::Value, ConfKv::UpdatedAt])
            .values_panic(vec![
                CREDENTIAL_SALT_KEY.into(),
                crypto::generate_salt().into(),
                chrono::Utc::now().into(),
            ])
            .on_conflict(OnConflict::column(ConfKv::Key).do_nothing().to_owned())
            .to_owned();
        manager.exec_stmt(insert).await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(ConfKv::Table).to_owned())
            .await
    }
}

// store/migration：表结构变更唯一入口（红线 §6）。
// 职责：聚合全部迁移版本并维护 seaql_migrations 版本表，随应用启动执行。

pub mod m0001_init;
pub mod m0002_llm_config;
pub mod m0003_conf_provider_model;
pub mod m0004_message_reasoning;
pub mod m0005_model_default_rename;
pub mod m0006_conf_kv;

use sea_orm_migration::prelude::*;

/// 迁移聚合器：sea-orm 提供的 MigratorTrait 负责版本比对与顺序执行
pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![
            Box::new(m0001_init::Migration),
            Box::new(m0002_llm_config::Migration),
            Box::new(m0003_conf_provider_model::Migration),
            Box::new(m0004_message_reasoning::Migration),
            Box::new(m0005_model_default_rename::Migration),
            Box::new(m0006_conf_kv::Migration),
        ]
    }
}

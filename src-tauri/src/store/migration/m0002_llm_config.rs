// store/migration/m0002_llm_config.rs：llm_config 单行配置表（ADR-008 用户决策 1）。
// 单行配置：id 恒为 1（应用层 upsert 保证），无行时 service 层返回出厂默认——
// migration 保持纯 DDL，默认值逻辑收敛在 service::config::get 一处。

use sea_orm_migration::prelude::*;

/// 第二个迁移：llm_config 建表（红线 §6：DDL 只走 migration）
#[derive(DeriveMigrationName)]
pub struct Migration;

#[derive(DeriveIden)]
enum LlmConfig {
    Table,
    /// 恒为 1（单行配置，upsert）
    Id,
    /// genai resolver 形式 "provider:model"
    Model,
    /// 自定义端点（本地 Ollama / 中转站）；NULL 走 genai 默认解析
    BaseUrl,
    /// 密钥（仅经本表持久化，禁日志；端侧单用户明文入库为 ADR-008 已声明取舍）
    ApiKey,
    /// 上下文窗口 token 数（ADR-009 压缩阈值判定的输入，本期仅存储）
    ContextWindow,
    /// 采样温度；NULL 用模型默认
    Temperature,
    UpdatedAt,
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    // 签名与 trait 定义逐字对齐（&SchemaManager 嵌套生命周期省略，同 m0001）
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(LlmConfig::Table)
                    .col(ColumnDef::new(LlmConfig::Id).integer().not_null().primary_key())
                    .col(ColumnDef::new(LlmConfig::Model).string().not_null())
                    .col(ColumnDef::new(LlmConfig::BaseUrl).string().null())
                    .col(ColumnDef::new(LlmConfig::ApiKey).string().null())
                    .col(ColumnDef::new(LlmConfig::ContextWindow).big_integer().not_null())
                    .col(ColumnDef::new(LlmConfig::Temperature).float().null())
                    .col(ColumnDef::new(LlmConfig::UpdatedAt).timestamp_with_time_zone().not_null())
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.drop_table(Table::drop().table(LlmConfig::Table).to_owned()).await
    }
}

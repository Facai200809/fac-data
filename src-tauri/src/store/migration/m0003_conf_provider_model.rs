// store/migration/m0003_conf_provider_model.rs：配置表拆分（用户决策）。
// llm_config 单行表 → conf_provider / conf_model 两表（一对多）：
// 多服务商 + 多模型并存，模型行 is_active 标记循环当前使用的唯一激活配置。
// 应用级主库表主键一律 UUID（coding-rule §4）；旧 llm_config 整表移除（开发期无存量数据需迁移）。

use sea_orm_migration::prelude::*;

/// 第三个迁移：配置表拆分
#[derive(DeriveMigrationName)]
pub struct Migration;

#[derive(DeriveIden)]
enum ConfProvider {
    Table,
    /// UUID 主键（coding-rule §4）
    Id,
    /// 显示名（如 "智谱 GLM Coding Plan"）
    Name,
    /// genai 命名空间（如 zai_coding / openai）；NULL = 裸模型名
    Namespace,
    /// 自定义端点；NULL 走 genai 默认解析
    BaseUrl,
    /// API key（仅经本表持久化，禁日志）
    ApiKey,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum ConfModel {
    Table,
    /// UUID 主键
    Id,
    /// 所属服务商（FK 级联删除：删 provider 连带删其下模型）
    ProviderId,
    /// 模型名（不带命名空间前缀）
    ModelName,
    /// 上下文窗口 token 数（ADR-009 阈值输入）
    ContextWindow,
    /// 采样温度；NULL 用模型默认
    Temperature,
    /// 循环当前使用的激活配置（全局唯一激活，service 层保证）
    IsActive,
    UpdatedAt,
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    // 签名与 trait 定义逐字对齐（&SchemaManager 嵌套生命周期省略，同 m0001）
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.drop_table(Table::drop().table(Alias::new("llm_config")).to_owned()).await?;

        manager
            .create_table(
                Table::create()
                    .table(ConfProvider::Table)
                    .col(ColumnDef::new(ConfProvider::Id).string().not_null().primary_key())
                    .col(ColumnDef::new(ConfProvider::Name).string().not_null())
                    .col(ColumnDef::new(ConfProvider::Namespace).string().null())
                    .col(ColumnDef::new(ConfProvider::BaseUrl).string().null())
                    .col(ColumnDef::new(ConfProvider::ApiKey).string().null())
                    .col(ColumnDef::new(ConfProvider::CreatedAt).timestamp_with_time_zone().not_null())
                    .col(ColumnDef::new(ConfProvider::UpdatedAt).timestamp_with_time_zone().not_null())
                    .to_owned(),
            )
            .await?;

        manager
            .create_table(
                Table::create()
                    .table(ConfModel::Table)
                    .col(ColumnDef::new(ConfModel::Id).string().not_null().primary_key())
                    .col(ColumnDef::new(ConfModel::ProviderId).string().not_null())
                    .col(ColumnDef::new(ConfModel::ModelName).string().not_null())
                    .col(ColumnDef::new(ConfModel::ContextWindow).big_integer().not_null())
                    .col(ColumnDef::new(ConfModel::Temperature).float().null())
                    .col(ColumnDef::new(ConfModel::IsActive).boolean().not_null().default(false))
                    .col(ColumnDef::new(ConfModel::UpdatedAt).timestamp_with_time_zone().not_null())
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_conf_model_provider")
                            .from(ConfModel::Table, ConfModel::ProviderId)
                            .to(ConfProvider::Table, ConfProvider::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        // 同一服务商下模型名唯一（防重复添加）
        manager
            .create_index(
                Index::create()
                    .name("idx_conf_model_provider_model")
                    .table(ConfModel::Table)
                    .col(ConfModel::ProviderId)
                    .col(ConfModel::ModelName)
                    .unique()
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.drop_table(Table::drop().table(ConfModel::Table).to_owned()).await?;
        manager.drop_table(Table::drop().table(ConfProvider::Table).to_owned()).await?;
        // 恢复旧单行表（回滚兼容）
        manager
            .create_table(
                Table::create()
                    .table(Alias::new("llm_config"))
                    .col(ColumnDef::new(Alias::new("id")).integer().not_null().primary_key())
                    .col(ColumnDef::new(Alias::new("model")).string().not_null())
                    .col(ColumnDef::new(Alias::new("base_url")).string().null())
                    .col(ColumnDef::new(Alias::new("api_key")).string().null())
                    .col(ColumnDef::new(Alias::new("context_window")).big_integer().not_null())
                    .col(ColumnDef::new(Alias::new("temperature")).float().null())
                    .col(ColumnDef::new(Alias::new("updated_at")).timestamp_with_time_zone().not_null())
                    .to_owned(),
            )
            .await
    }
}

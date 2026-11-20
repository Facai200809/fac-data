// store/migration/m0005_model_default_rename.rs：conf_model 列语义重命名。
// is_active（"循环激活配置"）→ is_default（"默认模型"）：模型选择权移交对话输入区，
// 每次发送可携带 model_id 临时指定；表内唯一默认标记仅作为 prompt bar 的初始选中值。

use sea_orm_migration::prelude::*;

/// 第五个迁移：is_active → is_default 列重命名
#[derive(DeriveMigrationName)]
pub struct Migration;

#[derive(DeriveIden)]
enum ConfModel {
    Table,
    IsActive,
    IsDefault,
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(ConfModel::Table)
                    .rename_column(ConfModel::IsActive, ConfModel::IsDefault)
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(ConfModel::Table)
                    .rename_column(ConfModel::IsDefault, ConfModel::IsActive)
                    .to_owned(),
            )
            .await
    }
}

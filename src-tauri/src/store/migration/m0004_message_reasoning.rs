// store/migration/m0004_message_reasoning.rs：message 表增加 reasoning 列。
// assistant 消息的思维链（模型 reasoning 输出）随消息落库，历史会话可回放；
// NULL = 该消息无 reasoning（user / tool 消息与不支持思维链的模型轮次）。

use sea_orm_migration::prelude::*;

/// 第四个迁移：message 表加 reasoning 列
#[derive(DeriveMigrationName)]
pub struct Migration;

#[derive(DeriveIden)]
enum Message {
    Table,
    /// assistant 思维链正文；NULL = 无 reasoning
    Reasoning,
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(Message::Table)
                    .add_column(ColumnDef::new(Message::Reasoning).text().null())
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(Message::Table)
                    .drop_column(Message::Reasoning)
                    .to_owned(),
            )
            .await
    }
}

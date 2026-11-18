// store/migration/m0001_init.rs：首个迁移——project / conversation / message 三张表。
// 三张表均为 uuid 文本主键，由应用层生成（service 层 new），不用自增主键——
// id 是跨端 DTO 身份，与 IPC / 前端直接对应；
// 级联删除在数据库层完成（ON DELETE CASCADE），service 层一条删除语句即可清理子孙数据。

use sea_orm_migration::prelude::*;

/// 首个迁移：三层会话模型建表
#[derive(DeriveMigrationName)]
pub struct Migration;

#[derive(DeriveIden)]
enum Project {
    Table,
    Id,
    Name,
    /// workspace 路径全局唯一（service 层先查再插给出语义化错误，约束兜底）
    Path,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum Conversation {
    Table,
    Id,
    ProjectId,
    Title,
    /// 一期默认 "deepseek:deepseek-chat"（service 层写入默认值）
    Model,
    /// active | archived
    Status,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum Message {
    Table,
    Id,
    ConversationId,
    /// 会话内单调递增，唯一性由 (conversation_id, seq) 联合唯一索引保证
    Seq,
    /// system | user | assistant | tool | summary
    Role,
    /// 允许空串（纯 tool_calls 消息）
    Content,
    /// 模型发起的工具调用数组（serde_json::Value）
    ToolCalls,
    /// role=tool 时对应的调用 id
    ToolCallId,
    /// complete | truncated
    Status,
    /// ADR-009 检查点预留：role=summary 时覆盖到的最大 seq
    CompactedUptoSeq,
    CreatedAt,
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    // 签名与 trait 定义逐字对齐（&SchemaManager 嵌套生命周期省略），
    // 显式标注 <'_> 会因 async-trait 脱糖出双生命周期导致 E0195
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // project
        manager
            .create_table(
                Table::create()
                    .table(Project::Table)
                    .col(ColumnDef::new(Project::Id).string().not_null().primary_key())
                    .col(ColumnDef::new(Project::Name).string().not_null())
                    .col(ColumnDef::new(Project::Path).string().not_null().unique_key())
                    .col(ColumnDef::new(Project::CreatedAt).timestamp_with_time_zone().not_null())
                    .col(ColumnDef::new(Project::UpdatedAt).timestamp_with_time_zone().not_null())
                    .to_owned(),
            )
            .await?;

        // conversation
        manager
            .create_table(
                Table::create()
                    .table(Conversation::Table)
                    .col(ColumnDef::new(Conversation::Id).string().not_null().primary_key())
                    .col(ColumnDef::new(Conversation::ProjectId).string().not_null())
                    .col(ColumnDef::new(Conversation::Title).string().not_null())
                    .col(ColumnDef::new(Conversation::Model).string().not_null())
                    .col(ColumnDef::new(Conversation::Status).string().not_null())
                    .col(ColumnDef::new(Conversation::CreatedAt).timestamp_with_time_zone().not_null())
                    .col(ColumnDef::new(Conversation::UpdatedAt).timestamp_with_time_zone().not_null())
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_conversation_project")
                            .from(Conversation::Table, Conversation::ProjectId)
                            .to(Project::Table, Project::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        // message
        manager
            .create_table(
                Table::create()
                    .table(Message::Table)
                    .col(ColumnDef::new(Message::Id).string().not_null().primary_key())
                    .col(ColumnDef::new(Message::ConversationId).string().not_null())
                    .col(ColumnDef::new(Message::Seq).big_integer().not_null())
                    .col(ColumnDef::new(Message::Role).string().not_null())
                    .col(ColumnDef::new(Message::Content).text().not_null())
                    .col(ColumnDef::new(Message::ToolCalls).json().null())
                    .col(ColumnDef::new(Message::ToolCallId).string().null())
                    .col(ColumnDef::new(Message::Status).string().not_null())
                    .col(ColumnDef::new(Message::CompactedUptoSeq).big_integer().null())
                    .col(ColumnDef::new(Message::CreatedAt).timestamp_with_time_zone().not_null())
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_message_conversation")
                            .from(Message::Table, Message::ConversationId)
                            .to(Conversation::Table, Conversation::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        // (conversation_id, seq) 联合唯一索引：seq 单调递增是会话回放与
        // before_seq 分页的秩序保证，数据库层兜底重复写入
        manager
            .create_index(
                Index::create()
                    .name("idx_message_conversation_seq")
                    .table(Message::Table)
                    .col(Message::ConversationId)
                    .col(Message::Seq)
                    .unique()
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // 逆序 drop：先索引与子表，后父表
        manager
            .drop_index(Index::drop().name("idx_message_conversation_seq").to_owned())
            .await?;
        manager.drop_table(Table::drop().table(Message::Table).to_owned()).await?;
        manager.drop_table(Table::drop().table(Conversation::Table).to_owned()).await?;
        manager.drop_table(Table::drop().table(Project::Table).to_owned()).await
    }
}

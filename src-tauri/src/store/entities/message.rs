// store/entities/message.rs：消息实体（会话内有序、完整落库的对话记录）。

use sea_orm::entity::prelude::*;

/// message 表模型，列与 migration m0001_init 一一对应
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "message")]
pub struct Model {
    /// uuid 文本主键，应用层生成
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    /// 所属会话 id（外键，级联删除）
    pub conversation_id: String,
    /// 会话内单调递增序号，(conversation_id, seq) 联合唯一
    pub seq: i64,
    /// system | user | assistant | tool | summary（语义约束由 service 常量保证）
    pub role: String,
    /// 消息正文，允许空串
    pub content: String,
    /// json 列：sea-orm with-json 特性下映射 serde_json::Value
    pub tool_calls: Option<Json>,
    /// role=tool 时对应的调用 id
    pub tool_call_id: Option<String>,
    /// assistant 思维链正文（m0004）；NULL = 无 reasoning
    pub reasoning: Option<String>,
    /// complete | truncated
    pub status: String,
    /// ADR-009 检查点预留
    pub compacted_upto_seq: Option<i64>,
    pub created_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::conversation::Entity",
        from = "Column::ConversationId",
        to = "super::conversation::Column::Id"
    )]
    Conversation,
}

/// message → conversation 的多对一关联
impl Related<super::conversation::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Conversation.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

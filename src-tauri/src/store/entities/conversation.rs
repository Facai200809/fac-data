// store/entities/conversation.rs：会话实体（隶属项目，消息有序容器）。

use sea_orm::entity::prelude::*;

/// conversation 表模型，列与 migration m0001_init 一一对应
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "conversation")]
pub struct Model {
    /// uuid 文本主键，应用层生成
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    /// 所属项目 id（外键，级联删除）
    pub project_id: String,
    pub title: String,
    /// genai resolver 形式，如 "deepseek:deepseek-chat"
    pub model: String,
    /// active | archived（语义约束由 service 常量保证，不引入 ActiveEnum）
    pub status: String,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::project::Entity",
        from = "Column::ProjectId",
        to = "super::project::Column::Id"
    )]
    Project,
    #[sea_orm(has_many = "super::message::Entity")]
    Message,
}

/// conversation → project 的多对一关联
impl Related<super::project::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Project.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

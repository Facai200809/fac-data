// store/entities/project.rs：项目实体（workspace 文件夹的元数据记录）。

use sea_orm::entity::prelude::*;

/// project 表模型，列与 migration m0001_init 一一对应
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "project")]
pub struct Model {
    /// uuid 文本主键，应用层生成
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    pub name: String,
    /// workspace 绝对路径，全局唯一
    pub path: String,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(has_many = "super::conversation::Entity")]
    Conversation,
}

/// project → conversation 的一对多关联（级联删除靠数据库 ON DELETE CASCADE，不在此层）
impl Related<super::conversation::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Conversation.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

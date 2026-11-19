// store/entities/conf_provider.rs：服务商配置实体（多行，UUID 主键）。

use sea_orm::entity::prelude::*;

/// conf_provider 表模型，列与 migration m0003 一一对应
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "conf_provider")]
pub struct Model {
    /// UUID 主键（coding-rule §4）
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    /// 显示名
    pub name: String,
    /// genai 命名空间（zai_coding / openai 等）；None = 裸模型名
    pub namespace: Option<String>,
    /// 自定义端点；None 走 genai 默认解析
    pub base_url: Option<String>,
    /// API key；None 时 genai 走环境变量解析
    pub api_key: Option<String>,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

/// conf_provider 1-N conf_model（模型行级联删除）
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(has_many = "super::conf_model::Entity")]
    ConfModel,
}

impl Related<super::conf_model::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::ConfModel.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

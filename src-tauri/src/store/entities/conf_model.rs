// store/entities/conf_model.rs：模型配置实体（多行，UUID 主键，挂 conf_provider）。

use sea_orm::entity::prelude::*;

/// conf_model 表模型，列与 migration m0003 一一对应
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "conf_model")]
pub struct Model {
    /// UUID 主键（coding-rule §4）
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    /// 所属服务商 UUID（FK 级联删除）
    pub provider_id: String,
    /// 模型名（不带命名空间前缀）
    pub model_name: String,
    /// 上下文窗口 token 数
    pub context_window: i64,
    /// 采样温度；None 用模型默认
    pub temperature: Option<f32>,
    /// 默认模型标记（全局唯一默认，service 层保证；prompt bar 初始选中值）
    pub is_default: bool,
    pub updated_at: DateTimeUtc,
}

/// conf_model N-1 conf_provider
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::conf_provider::Entity",
        from = "Column::ProviderId",
        to = "super::conf_provider::Column::Id",
        on_delete = "Cascade"
    )]
    ConfProvider,
}

impl Related<super::conf_provider::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::ConfProvider.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

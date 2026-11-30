// store/entities/conf_kv.rs：通用 KV 实体（key 主键，字符串）。
// 存零散单值配置（密钥盐等），不承载结构化业务数据——结构化配置仍走独立表
// （conf_provider / conf_model 先例）。主键语义是"键名"而非实体 ID，
// 属配置机制表，不适用 UUID 主键约定（计划 005 步骤 02 要点 3）。

use sea_orm::entity::prelude::*;

/// conf_kv 表模型，列与 migration m0006 一一对应
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "conf_kv")]
pub struct Model {
    /// 配置项键（主键）
    #[sea_orm(primary_key, auto_increment = false)]
    pub key: String,
    /// 配置项值（字符串形态，结构化由调用方解析）
    pub value: String,
    pub updated_at: DateTimeUtc,
}

/// conf_kv 无外键关系（KV 机制表不关联业务实体）
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}

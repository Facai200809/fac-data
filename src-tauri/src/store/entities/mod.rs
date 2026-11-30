// store/entities：SeaORM 实体定义。
// 职责：与 migration 表结构一一对应的 Model / ActiveModel / Entity / Relation；
//       实体类型不出 store 边界，对外只通过 service 暴露 shared DTO。

pub mod conf_kv;
pub mod conf_model;
pub mod conf_provider;
pub mod conversation;
pub mod message;
pub mod project;

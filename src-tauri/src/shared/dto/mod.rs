// shared/dto：跨模块共享的数据传输对象（IPC 入参/出参）。
// 约束：实体类型不出 store 边界，本目录是 store / app / 前端三方共享的唯一数据面；
//       所有结构统一 #[serde(rename_all = "camelCase")]，字段名与前端 types/ 镜像保持一致。

pub mod chat;

pub use chat::*;

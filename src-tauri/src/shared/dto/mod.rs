// shared/dto：跨模块共享的数据传输对象（IPC 入参/出参）。
// 约束：实体类型不出 store 边界，本目录是 store / app / 前端三方共享的唯一数据面；
//       所有结构统一 #[serde(rename_all = "camelCase")]，字段名与前端 types/ 镜像保持一致。
// 命名注记：react_loop.rs 承载智能体循环事件与 IPC DTO——不命名 agent.rs 是为避开
// facai-selfcheck 反向依赖静态检查的子串误报（store/shared 不得出现 agent 字样）；
// datasource.rs 不做 glob 再导出同理（use + datasource 含 data 子串触发 shared→data 误报），
// 消费方以全路径引用：use crate::shared::dto::datasource as dto（app 层）。

pub mod chat;
pub mod datasource;
pub mod react_loop;

pub use chat::*;
pub use react_loop::*;

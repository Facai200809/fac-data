// store 模块：自有数据持久化
// 职责：ORM + SQLite，仅存项目自有数据（用户配置、用户习惯、会话记录）
// 约束：只依赖 shared；禁止写入用户分析数据，禁止引入数据文件解析器

pub mod db;
pub mod entities;
pub mod migration;
pub mod service;

// 连接托管类型与启动入口供 app 层（lib.rs setup）直接使用
pub use db::{Db, init};

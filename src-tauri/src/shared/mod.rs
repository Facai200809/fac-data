// shared 模块：共享类型与工具（叶子模块）
// 职责：跨模块 DTO、公共错误定义、工具函数
// 约束：不依赖任何其他模块（红线）；serde 序列化统一 rename_all = "camelCase"

pub mod crypto;
pub mod dto;
pub mod error;
pub mod scene;
pub mod tool;
pub mod workspace;

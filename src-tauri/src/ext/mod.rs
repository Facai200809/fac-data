// ext 模块：扩展系统
// 职责：用户自定义 MCP 与 Skill 的加载、注册与管理
// 约束：只依赖 shared；禁止直接访问数据源（须经 data 模块）

pub mod mcp;

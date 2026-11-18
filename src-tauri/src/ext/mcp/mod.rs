// ext/mcp/mod.rs：MCP 子模块门面。
// 对外仅暴露连接抽象、工具描述与适配入口；McpTool 为内部实现细节。

mod adapter;

pub use adapter::{adapt, McpToolChannel, McpToolDescriptor};

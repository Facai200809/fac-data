// ext/mcp/adapter.rs：MCP → Tool 同构适配器（ADR-007）。
// 职责：定义 MCP 连接抽象 McpToolChannel（协议无关的最小工具面），并把每个
// MCP 工具描述包装为同一 shared::tool::Tool——「接一个 MCP server = 注册 N 个工具」。
// trait 拆层的目的：ext 不引 rmcp 依赖即可完成同构适配与测试（真实 rmcp 连接另立计划）。

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;

use crate::shared::error::AppError;
use crate::shared::tool::{Tool, ToolContext, ToolDesc, ToolOutput};

/// MCP server 暴露的单个工具描述（与 MCP 协议 tools/list 字段一一对应）
#[derive(Debug, Clone)]
pub struct McpToolDescriptor {
    pub name: String,
    pub description: String,
    /// MCP inputSchema（JSON Schema object），直接作为 ToolDesc.parameters
    pub input_schema: Value,
}

/// MCP 连接抽象：协议无关的最小工具面。
/// 真实实现（rmcp 客户端，另立计划）与测试 fake server 都实现本 trait。
#[async_trait]
pub trait McpToolChannel: Send + Sync {
    /// 工具发现（MCP tools/list）
    async fn list_tools(&self) -> Result<Vec<McpToolDescriptor>, AppError>;

    /// 工具调用（MCP tools/call），返回文本形态结果
    async fn call_tool(&self, name: &str, args: Value) -> Result<String, AppError>;
}

/// 单个 MCP 工具的 Tool 实现：desc 缓存 + 执行转发 channel。
/// ToolContext 对 MCP 工具不透传：MCP server 运行在进程外，workspace 路径对其无意义
/// （首包不向 MCP server 暴露本地文件系统语义，计划 08 要点 3）。
struct McpTool {
    desc: ToolDesc,
    channel: Arc<dyn McpToolChannel>,
}

#[async_trait]
impl Tool for McpTool {
    fn desc(&self) -> &ToolDesc {
        &self.desc
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> Result<ToolOutput, AppError> {
        let text = self.channel.call_tool(&self.desc.name, args).await?;
        Ok(ToolOutput::text_only(text))
    }
}

/// 工具发现 + 同构适配：list_tools → 每个描述包装为 Arc<dyn Tool>。
/// MCP 工具名不做前缀改写（计划 08 要点 4）：保留 server 原始名，
/// 冲突交给 registry 的「外部覆盖 + warn」规则。
/// 空 server（无工具）返回空 Vec，不视为错误。
pub async fn adapt(channel: Arc<dyn McpToolChannel>) -> Result<Vec<Arc<dyn Tool>>, AppError> {
    let descriptors = channel.list_tools().await?;
    Ok(descriptors
        .into_iter()
        .map(|d| {
            Arc::new(McpTool {
                desc: ToolDesc {
                    name: d.name,
                    description: d.description,
                    parameters: d.input_schema,
                },
                channel: Arc::clone(&channel),
            }) as Arc<dyn Tool>
        })
        .collect())
}

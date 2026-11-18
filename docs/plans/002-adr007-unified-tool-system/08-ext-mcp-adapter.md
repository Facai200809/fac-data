# 步骤 08：ext MCP 适配器（同构接入 + fake channel 验证）

> 文件：`src-tauri/src/ext/mod.rs`、`src-tauri/src/ext/mcp/mod.rs`（新建）、`src-tauri/src/ext/mcp/adapter.rs`（新建）、`src-tauri/tests/ext_mcp_adapter.rs`（新建）
> 依赖：[步骤 01](./01-shared-tool-abstraction.md)（shared::Tool；与步骤 02-07 可并行）

---

## 目标

在 ext 模块定义 MCP 连接抽象 `McpToolChannel`，并把它适配为 `shared::tool::Tool`——「接一个 MCP server = 注册 N 个工具」（ADR-007）。本计划以测试内 fake channel 端到端验证同构契约；真实 rmcp 连接与 server 配置管理另立计划。

---

## 模块结构

```
src-tauri/src/ext/
├── mod.rs              ← 扩展：pub mod mcp; 导出公开面
└── mcp/
    ├── mod.rs          ← 新建：门面导出（McpToolChannel / McpToolDescriptor / adapt）
    └── adapter.rs      ← 新建
```

---

## 核心定义

### ext/mcp/adapter.rs

```rust
/// MCP server 暴露的单个工具描述（与 MCP 协议 tools/list 字段一一对应）
#[derive(Debug, Clone)]
pub struct McpToolDescriptor {
    pub name: String,
    pub description: String,
    /// MCP inputSchema（JSON Schema object），直接作为 ToolDesc.parameters
    pub input_schema: serde_json::Value,
}

/// MCP 连接抽象：协议无关的最小工具面。
/// 真实实现（rmcp 客户端，另立计划）与测试 fake server 都实现本 trait；
/// 拆出 trait 的目的：ext 不引 rmcp 依赖即可完成同构适配与测试。
#[async_trait]
pub trait McpToolChannel: Send + Sync {
    /// 工具发现（MCP tools/list）
    async fn list_tools(&self) -> Result<Vec<McpToolDescriptor>, AppError>;
    /// 工具调用（MCP tools/call），返回文本形态结果
    async fn call_tool(&self, name: &str, args: serde_json::Value) -> Result<String, AppError>;
}

/// 单个 MCP 工具的 Tool 实现：desc 缓存 + 执行转发 channel
struct McpTool {
    desc: ToolDesc,
    channel: std::sync::Arc<dyn McpToolChannel>,
}

#[async_trait]
impl Tool for McpTool {
    fn desc(&self) -> &ToolDesc { &self.desc }
    async fn execute(&self, _ctx: &ToolContext, args: Value) -> Result<ToolOutput, AppError> {
        let text = self.channel.call_tool(&self.desc.name, args).await?;
        Ok(ToolOutput::text_only(text))
    }
}

/// 工具发现 + 同构适配：list_tools → 每个描述包装为 Arc<dyn Tool>。
/// 空 server（无工具）返回空 Vec，不视为错误。
pub async fn adapt(channel: Arc<dyn McpToolChannel>) -> Result<Vec<Arc<dyn Tool>>, AppError> { /* ... */ }
```

### src-tauri/tests/ext_mcp_adapter.rs（集成测试）

```
mod common;
// 测试内 FakeChannel：固定工具清单（如 echo / add），call_tool 返回可断言的确定性文本
// test_adapt_returns_one_tool_per_mcp_descriptor       —— 数量与名称/描述/schema 一致
// test_adapted_tool_execute_forwards_args_to_channel   —— 经 Tool::execute 调用，入参原样到 channel，文本回传
// test_adapt_empty_server_returns_empty_vec            —— 空工具清单合法
// test_adapted_tools_register_into_registry_and_execute —— 与步骤 07 registry 联测：fake MCP 工具注册后经 registry.execute 调用成功
```

---

## 调用关系

```
（未来 rmcp 计划）真实 MCP 连接 ─┐
                              ├─ 实现 McpToolChannel
（本计划）tests FakeChannel ───┘
                              ▼
ext::mcp::adapt(channel) ──▶ Vec<Arc<dyn Tool>>（每个 MCP 工具 = 一个 Tool）
                              │
                              ▼（步骤 07）ToolRegistry::build(scene, extra) 注册
循环/测试经 registry.execute(name, args) —— 与 builtin 工具完全同构，零分支
```

---

## 设计要点

1. **trait 拆层是本步骤的核心决策**：直接引 rmcp 会让「适配器同构」与「协议接入」耦合在一个计划里且难以测试。`McpToolChannel` 把 ext 的交付面缩到最小（两个方法），rmcp 计划只需交付 trait 的真实实现 + 配置管理，适配层与本计划的测试全部复用。
2. **同构的最终证明是联测**（test_adapted_tools_register_into_registry_and_execute）：MCP 工具经 adapt → registry 注册 → registry.execute 走通，与 builtin 在同一执行路径上无任何分支——这是 ADR-007「循环层无感知」决策的可执行验证。
3. **ToolContext 对 MCP 工具不透传**：MCP server 运行在进程外，workspace 路径对其无意义（首包不向 MCP server 暴露本地文件系统语义），execute 显式忽略 ctx；未来若需要向受信扩展传上下文，属扩展协议演进，届时修订 ext 契约。
4. **MCP 工具名不做前缀改写**：保留 server 原始名，冲突交给 registry 的「外部覆盖 + warn」规则（步骤 07 要点 1）——改写名字会破坏模型对工具名的引用一致性，且 ADR 已明确优先级语义。
5. **ext 零数据源感知**：适配层只搬运「描述 + 调用」，不触及 calamine/csv/连接初始化（领域红线 §1 的 ext 检测项继续成立）。

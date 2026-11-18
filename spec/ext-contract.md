# spec/ext-contract.md — ext 扩展行为契约

> 源码映射：`src-tauri/src/ext/`（见 pipeline.config.yaml `spec_mapping`）
> 本模块行为变更时，须同步更新本文件（/facai-contract）。

## 行为契约清单

| 标识符 | 描述 |
|-------|------|
| （待实现后登记） | 用户自定义 MCP 与 Skill 的加载、注册与管理 |
| `ext.mcp.channel` | MCP 连接抽象为 McpToolChannel（list_tools/call_tool 两方法），真实 rmcp 实现与测试 fake 共用该 trait |
| `ext.mcp.adapter-iso` | adapt 将每个 MCP 工具描述包装为同一 shared::tool::Tool，与 builtin 在注册表中同构执行，循环零分支；MCP 工具名不做前缀改写，冲突交 registry 覆盖规则 |

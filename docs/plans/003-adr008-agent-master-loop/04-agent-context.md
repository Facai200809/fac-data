# 步骤 04：agent 上下文模型（AgentMessage + genai 互转 + load_context + 场景提示词）

> 文件：`src-tauri/src/agent/message.rs`、`src-tauri/src/agent/prompts.rs`、`src-tauri/src/agent/mod.rs`
> 依赖：[步骤 03](./03-store-message-extend.md)（list_all / ToolCallDto 形状）

---

## 目标

定义循环内存上下文消息类型 `AgentMessage`，提供与 genai `ChatMessage` 的转换和历史库重建（load_context）；定义三场景系统提示词。循环与 provider 只认识本层类型，不直接操作 genai 消息与 DTO。

---

## 模块结构

```
src-tauri/src/agent/
├── mod.rs       ← 扩展：pub mod message; pub mod prompts;
├── message.rs   ← [新] AgentMessage / ToolCall + 互转 + load_context
└── prompts.rs   ← [新] system_prompt(scene) + 提示词常量
```

---

## 核心定义

### agent/message.rs

```rust
/// 工具调用（循环内存态；落库时序列化为 shared::dto::agent::ToolCallDto 形状 JSON）
#[derive(Debug, Clone)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub args: serde_json::Value,
}

/// 循环上下文消息（设计文档 §3.2 精简版）：
/// System 不入列（每次调用经 ChatRequest.system 注入，场景可变不落库）；
/// Summary 预留 ADR-009（本期无写入来源）。
#[derive(Debug, Clone)]
pub enum AgentMessage {
    User(String),
    Assistant { content: String, tool_calls: Vec<ToolCall> },   // content 允许空串
    ToolResult { call_id: String, text: String },
}

impl AgentMessage {
    /// → genai 消息：
    /// User            → ChatMessage::user(text)
    /// Assistant       → 有 tool_calls：ChatMessage::assistant_tool_calls(...)（genai 提供
    ///                   Vec<ToolCall> → ChatMessage 的构造路径，编码期按 0.7 实际签名核对）；
    ///                   无 tool_calls：ChatMessage::assistant(content)
    /// ToolResult      → ChatMessage::tool(call_id, text)（genai tool 角色消息）
    pub fn to_genai(&self) -> genai::chat::ChatMessage;

    /// genai 流式轮产物 → 上下文消息（provider 消费流后组装，步骤 05 调用）
    pub fn assistant_from_turn(text: String, tool_calls: Vec<ToolCall>) -> AgentMessage;
}

/// 历史库重建：store list_all 读回 → 按 role 投影
/// user      → AgentMessage::User(content)
/// assistant → AgentMessage::Assistant { content, tool_calls: 解析 tool_calls JSON }
/// tool      → AgentMessage::ToolResult { call_id: tool_call_id, text: content }
/// system / summary → 跳过（本期无写入来源；summary 检查点规则随 ADR-009 接入）
/// tool_calls JSON 解析失败 → 跳过该数组（content 仍保留）并 tracing::warn，不炸载入
pub async fn load_context(db: &DatabaseConnection, conversation_id: &str) -> Result<Vec<AgentMessage>, AppError>;
```

### agent/prompts.rs

```rust
/// 场景系统提示词：三场景共享的底座描述（角色、workspace 约定、工具使用准则、
/// 描述性统计领域边界）+ 场景差异化段落（问数 / 看板 / 报表的目标与产物要求）。
/// 提示词文案为中文常量；场景间只拼接段落，循环零分支。
pub fn system_prompt(scene: Scene) -> String;
```

---

## 调用关系

```
store list_all（步骤 03）
        ▼
load_context ──▶ Vec<AgentMessage> ──┬─▶ provider::chat_turn（to_genai 构造 ChatRequest.messages，步骤 05）
                                     ├─▶ loop_guard::observe / detect（信号统计，步骤 06）
                                     └─▶ run_loop 持有 &mut 推进（步骤 07）
prompts::system_prompt ──▶ ChatRequest.system（每轮请求注入）
```

---

## 设计要点

1. **System 提示词不落库、每次注入**：场景提示词是循环的控制面而非对话内容——scene 由 agent_send 入参携带（用户决策 3），同会话可换场景；若落库，历史重建会与当前 scene 冲突。genai `ChatRequest.system` 字段天然分离 system 与 messages，每轮注入即可。
2. **修正提示词（loop_guard 产出）同样不落库**：属于循环控制面，落库会污染用户可见历史与语义检索；上下文重建后由 guard 重新检测再注入，语义无损。此约定随步骤 06/07 落实。
3. **互转收敛在 message.rs**：genai 类型只出现在 message.rs 与 provider.rs（步骤 05）；loop.rs 全程操作 AgentMessage。genai 升级改 API 时只动两个文件（ADR-008 负面后果"能力受 genai 版本约束"的缓解）。
4. **历史解析容错**：tool_calls JSON 解析失败只丢 tool_calls 保留 content 并告警——历史数据是持久层事实，载入失败不应阻断会话继续；比"解析失败报错"更符合旁路持久化的容错语义。
5. **assistant_tool_calls 的构造签名编码期核对**：genai 0.7 提供 `ChatMessage::from(Vec<ToolCall>)` 与 thought_signatures 保留路径（已核实存在），计划不锁具体构造器写法，编码期以 0.7.1 实际 API 为准；接口边界（AgentMessage 语义）不变。

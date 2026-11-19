# 步骤 05：agent provider（genai 薄封装）

> 文件：`src-tauri/src/agent/provider.rs`、`src-tauri/src/agent/mod.rs`
> 依赖：[步骤 01](./01-shared-agent-types.md)（LlmConfigDto / ToolDesc / genai 依赖）、[步骤 02](./02-store-llm-config.md)（配置读取）、[步骤 04](./04-agent-context.md)（AgentMessage / ToolCall）

---

## 目标

genai 薄封装：用户配置 → ChatRequest / ChatOptions / ServiceTarget，流式消费 → `ChatTurn`，取消令牌可中断流等待。协议细节全部下沉 genai（ADR-008：不自建 Provider trait、不自写协议栈）。

---

## 模块结构

```
src-tauri/src/agent/
├── mod.rs         ← 扩展：pub mod provider;
└── provider.rs    ← [新] LoopProvider + ChatTurn + TurnResult
```

---

## 核心定义

```rust
/// 一轮模型输出（流式聚合完成后的完整产物）
#[derive(Debug)]
pub struct ChatTurn {
    /// assistant 文本（可为空串：纯 tool_calls 轮）
    pub text: String,
    pub tool_calls: Vec<ToolCall>,
    pub stop_reason: Option<genai::chat::StopReason>,
}

/// 单轮结果：Completed 正常聚合完成；Cancelled 用户取消（聚合文本保留供落库）
#[derive(Debug)]
pub enum TurnResult {
    Completed(ChatTurn),
    Cancelled { partial_text: String, partial_calls: Vec<ToolCall> },
}

/// genai 薄封装（每循环实例化一次；Client 内部自带连接管理）
pub struct LoopProvider { client: genai::Client }

impl LoopProvider {
    pub fn new() -> Result<Self, AppError>;

    /// 执行一轮流式对话（每轮循环调用一次）：
    /// 1) 模型与鉴权解析：cfg.model 为 "provider:model" 形式直接交给 genai 解析；
    ///    cfg.base_url / cfg.api_key 存在时构造 ServiceTarget 直通
    ///    （adapter 由 model 前缀推断、endpoint = base_url、auth = api_key，
    ///     genai 0.7 resolver API：client.resolve_service_target / ProviderConfig，
    ///     编码期按 0.7.1 实际构造签名核对）；两者皆 None 走 genai 默认解析（环境变量）
    /// 2) 请求构造：ChatRequest { system: Some(system),
    ///     messages: messages.iter().map(AgentMessage::to_genai),
    ///     tools: Some(tools.iter().map(to_genai_tool)) }
    ///    to_genai_tool：genai::chat::Tool { name: ToolName::Custom(desc.name),
    ///     description: Some(desc.description), schema: Some(desc.parameters),
    ///     ..Default::default() } —— shared::ToolDesc 与 genai Tool 天然对齐（ADR-007 铺垫）
    /// 3) ChatOptions：cfg.temperature → with_temperature；开启流式内容捕获
    /// 4) exec_chat_stream 消费 ChatStreamEvent：
    ///     Chunk(text)       → on_delta(text) + 累计
    ///     ToolCallChunk     → 按 call_id 累计（fn_name / fn_arguments 分片拼装，字段编码期核对）
    ///     End               → 组装 ChatTurn（tool_calls 补齐 call_id 序号兜底）
    ///     Heartbeat / Start / ReasoningChunk → 忽略（reasoning 本期不呈现）
    /// 5) 取消：tokio::select! { 流消费 / cancel.cancelled() } → TurnResult::Cancelled
    ///    （流中取消不等 End；已聚合的 partial 保留）
    pub async fn chat_turn(
        &self,
        cfg: &LlmConfigDto,
        system: &str,
        messages: &[AgentMessage],
        tools: &[ToolDesc],
        on_delta: &dyn Fn(&str),
        cancel: &tokio_util::sync::CancellationToken,
    ) -> Result<TurnResult, AppError>;
}
```

---

## 调用关系

```
run_loop（步骤 07）
    │ cfg = store::service::config::get
    ▼
LoopProvider::chat_turn ─┬─▶ genai Client::exec_chat_stream（协议全部下沉 genai）
                         ├─▶ on_delta ──▶ run_loop emit AgentEvent::TokenDelta
                         └─▶ cancel（tokio-util CancellationToken，app/LoopManager 注入）
    产物 ChatTurn ──▶ AgentMessage::assistant_from_turn（步骤 04）
```

---

## 设计要点

1. **ServiceTarget 直通而非全局 resolver**：api_key/base_url 是每次请求的动态配置（设置页可随时改）；构造 ServiceTarget 传给 `exec_chat(model, req, opts)` 的 ModelSpec 入口（`Into<ModelSpec>` 接受 ServiceTarget，已核实），不污染全局 Client 状态，多会话多配置天然隔离。未配置时回落 genai 默认解析（环境变量），本地 Ollama 零配置可用。
2. **流式只处理 Chunk / ToolCallChunk / End**：与设计文档 §4.2 边界一致——只流式 assistant 文本；tool_calls 由分片拼装、不流式对外（前端只见 ToolCallStarted）；reasoning 内容本期不呈现不转发（后续要做思考过程展示时加一种事件即可）。
3. **取消是"中断等待"而非"丢弃产物"**：TurnResult::Cancelled 携带 partial，循环层负责把已聚合文本落库（设计文档 §4.2：取消边界落库避免丢上下文）；provider 不管持久化，保持单一职责。
4. **chat_turn 返回 TurnResult 而非把取消当 Err**：取消是正常交互路径，用 Err 表达会迫使上层把"用户主动取消"与"协议失败"混在一个错误分支里处理；显式枚举让 run_loop 的 match 直观。
5. **provider 无状态化**：LoopProvider 只持 genai Client；模型/温度/工具都按调用入参传入——同一 provider 实例可服务任意会话与场景，与"循环只一份"一致。
6. **genai 类型隔离面**：genai 类型只出现在 provider.rs 与 message.rs（步骤 04）；本文件是协议层唯一汇口，genai 升级适配面收敛于此。

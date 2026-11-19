# 步骤 01：shared 层事件协议与 DTO + Cargo 依赖

> 文件：`src-tauri/Cargo.toml`、`src-tauri/src/shared/scene.rs`、`src-tauri/src/shared/dto/agent.rs`、`src-tauri/src/shared/error.rs`、`src-tauri/src/shared/mod.rs`、`src-tauri/src/shared/dto/mod.rs`、`src-tauri/src/agent/registry.rs`（Scene 迁移修订）
> 依赖：无

---

## 目标

引入 genai / tokio-util / futures 三个依赖；把 `Scene` 从 agent 下沉 shared（IPC DTO 与工具装配共用同一类型）；定义事件协议 `AgentEvent`、循环 IPC 入出参 DTO 与 `AppError::AgentBusy`。

---

## 模块结构

```
src-tauri/src/shared/
├── mod.rs              ← 扩展：pub mod scene; 导出 scene
├── error.rs            ← 扩展：AgentBusy 变体 + code 映射
├── scene.rs            ← [新] Scene 枚举
└── dto/
    ├── mod.rs          ← 扩展：pub mod agent;
    └── agent.rs        ← [新] 事件协议 + 循环 IPC DTO + LLM 配置 DTO
src-tauri/src/agent/registry.rs ← 修订：删除本地 Scene，改用 crate::shared::scene::Scene
```

---

## 核心定义

### Cargo.toml 新增依赖

```toml
[dependencies]
# 多厂商模型统一接入（ADR-008）；锁定 minor，升级需全量测试（供应链风险缓解）
genai = { version = "0.7", features = [] }
# 循环取消令牌（tokio_util::sync::CancellationToken）
tokio-util = "0.7"
# genai ChatStream 消费需 StreamExt
futures = "0.3"
```

### shared/scene.rs

```rust
/// 会话场景（ADR-008：三场景 = 同一循环 + 不同工具集与系统提示）。
/// 从 agent::registry 下沉 shared：IPC 入参（shared DTO）与工具装配（agent registry）
/// 共用同一类型，避免字符串 DTO + agent 层转换的双份定义。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Scene {
    /// AI 问数
    Ask,
    /// AI 出看板
    Dashboard,
    /// AI 出报表
    Report,
}
```

### shared/dto/agent.rs

```rust
use chrono::{DateTime, Utc};
use serde_json::Value;
use super::chat::MessageDto;   // AgentSendOutput 引用既有消息 DTO

/// 工具调用信息（事件负载与 DTO 共用；tool_calls 落库 JSON 结构同此形状）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCallDto {
    pub id: String,
    pub name: String,
    pub args: Value,
}

/// 循环结束原因（serde unit 变体序列化为小写字符串：answer / stuck / cancelled / error）
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FinishReason {
    /// 正常产出最终答案
    Answer,
    /// 死循环兜底终止（连续修正无效）
    Stuck,
    /// 用户取消
    Cancelled,
    /// 执行期错误（模型调用失败等）
    Error,
}

/// 循环事件协议（ADR-008）：agent 产出 → app 经 Tauri event 推送 → 前端渲染。
/// tag = "type" 可辨识联合；每个 struct 变体需 #[serde(rename_all = "camelCase")] 保证字段名。
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum AgentEvent {
    LoopStarted { conversation_id: String, scene: Scene },
    /// 第 N 轮迭代开始
    LoopStep { conversation_id: String, step: u32 },
    /// assistant 文本流式增量（只流式文本，tool_calls 不流式）
    TokenDelta { conversation_id: String, delta: String },
    ToolCallStarted { conversation_id: String, call: ToolCallDto },
    ToolCallFinished { conversation_id: String, call_id: String, output_summary: String },
    /// 终态事件：reason=error 时 message 携带语义化错误（原设计 Error 变体并入此处，减一个终态）
    LoopFinished { conversation_id: String, reason: FinishReason, message: String },
}

/// agent_send 入参：scene 由前端三态切换携带（用户决策 3）
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSendInput {
    pub conversation_id: String,
    pub text: String,
    pub scene: Scene,
}

/// agent_send 出参：用户消息已落库、循环已在后台启动（长任务走事件流，不阻塞 IPC）
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSendOutput {
    pub conversation_id: String,
    pub user_message: MessageDto,
}

/// LLM 模型配置出参（api_key 原样返回供设置页编辑；禁止写入日志）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmConfigDto {
    /// genai resolver 形式，如 "deepseek:deepseek-chat"
    pub model: String,
    /// 自定义端点（本地 Ollama / 中转站）；None 走 genai 默认解析
    pub base_url: Option<String>,
    /// API key；None 时 genai 走环境变量解析（DEEPSEEK_API_KEY 等）
    pub api_key: Option<String>,
    /// 模型上下文窗口（token 数），ADR-009 压缩阈值判定使用，本期仅存储
    pub context_window: u32,
    /// 采样温度；None 用模型默认
    pub temperature: Option<f32>,
    pub updated_at: DateTime<Utc>,
}

/// LLM 配置保存入参（upsert 单行）
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveLlmConfigInput {
    pub model: String,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub context_window: Option<u32>,
    pub temperature: Option<f32>,
}
```

### shared/error.rs 扩展

```rust
pub enum AppError {
    // ... 既有变体不变 ...
    /// 目标会话已有进行中的循环，拒绝并发执行
    #[error("智能体任务进行中: {0}")]
    AgentBusy(String),
}
// code() 映射：AppError::AgentBusy(_) => "agent_busy"
```

### agent/registry.rs 修订

```rust
// 删除本地 pub enum Scene，改为：
pub use crate::shared::scene::Scene;
```

---

## 调用关系

```
前端 types/agent.ts（步骤 09 镜像）
        ▲ serde(camelCase)
shared::dto::agent（AgentEvent / AgentSendInput / LlmConfigDto）
        △                △
   app/agent.rs      agent::loop（发射方）
        │                │ emit 回调
        ▼                ▼
  Tauri event      shared::scene::Scene ◀── agent::registry（工具装配）
```

---

## 设计要点

1. **Scene 下沉而非 DTO 字符串化**：Scene 同时出现在 IPC 入参（shared）与 registry 装配（agent）。下沉后两端用同一枚举，serde 直接序列化，无需"字符串 ↔ 枚举"转换层；符合"跨层共享的领域类型放共享层"的复用决策树——agent 内已有该实现，属"当前模块内已有 → 改造/扩展现有实现"。
2. **agent_send 采用"立即返回 + 后台任务"**：循环是分钟级长任务，阻塞式 IPC 会让前端 invoke promise 悬挂且无法中途取消；立即返回落库后的用户消息，过程与结果全部经事件流传达。终态以 `LoopFinished`（含 reason）为准。
3. **Error 并入 LoopFinished**：设计文档草案中 `Error` 与 `LoopFinished` 是两个终态事件，前端需要处理两个"结束"分支；合并后终态唯一，`reason=error` + `message` 覆盖原语义，前端状态机更简单。
4. **AppError::AgentBusy 独立变体**：同会话并发发送是交互态错误，前端需按 code 分支提示"任务进行中"；复用 Internal 会让前端无法区分。新增变体与既有变体同规格（thiserror + Serialize code/message）。
5. **genai 锁 minor 版本**：ADR-008 供应链风险缓解条款；genai 0.7.x 为当前最新稳定线（`exec_chat` / `exec_chat_stream` / `ChatRequest{system,messages,tools}` 已核实），API 变动集中在 patch 内可控。
6. **ToolContext 本期不扩**：工具只依赖 workspace，会话 id / 取消令牌无真实消费方；按"不为假想需求设计"不扩字段，未来 ack 沙箱按需再加。

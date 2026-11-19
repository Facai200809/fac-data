# AI 底座设计方案（master loop / builtin tools / 会话模型 / workspace）

> 状态：依据 ADR-006（数据模型）/007（工具体系）/008（master loop）/009（上下文压缩）的实现方案，落地代码走 `/facai-plan` → `/facai-coding`。
> 决策依据见 `decisions/008-agent-master-loop.md`、`decisions/007-unified-tool-system.md`、`decisions/006-project-conversation-data-model.md`。

## 1. 总览

AI 底座 = 一个极简 ReAct 主循环 + genai 模型接入 + 统一工具体系 + 三层会话模型（Project/Conversation/Message）+ workspace 文件夹约定。全部落在 Rust 后端，不新增顶层模块，`app`/`agent`/`store`/`shared` 四个模块内消化。

```
┌────────────────────────── agent 模块 ──────────────────────────┐
│  master loop（ReAct）                                           │
│     │ 上下文 = Conversation 的 Message 列表                      │
│     ▼                                                           │
│  genai（ChatRequest + Tools + 流式）──▶ 模型输出：文本 / tool_calls│
│     │ tool_calls                                                │
│     ▼                                                           │
│  ToolRegistry ──▶ Tool trait                                    │
│     ├── builtin 基础包（数据接入组 / 分析组 / 产物组）             │
│     └── ext 适配器（MCP 工具 → 同一 Tool trait）                 │
│     │ 每轮事件（token / 工具 / 观察 / 状态）                      │
│     ▼                                                           │
│  事件流 ──app──▶ Tauri event ──▶ 前端                            │
└─────────────────────────────────────────────────────────────────┘
        │ 持久化（旁路）                │ workspace 落盘
        ▼                              ▼
     store（SQLite：三张表）        project.path 文件夹（用户数据/产物）
```

## 2. 模块内结构

### 2.1 agent 模块（新增子模块）

```
src-tauri/src/agent/
├── mod.rs          ← 依赖声明与门面（run_loop 对 app 暴露）
├── react_loop.rs   ← ReAct 主循环：轮次推进、取消检查、事件发射（loop 是 Rust 关键字，模块名避让）
├── loop_guard.rs   ← 死循环检测守护器：每 20 轮检测，判定后生成修正提示词
├── token_estimator.rs ← token 字符级估算（允许高估，每轮执行；随 ADR-009 落地）
├── compactor.rs       ← 上下文压缩执行器：阈值判定 + LLM 总结压缩 + checkpointer 对接（随 ADR-009 落地）
├── message.rs      ← 循环上下文消息类型（与 genai 类型互转）
├── prompts.rs      ← 场景系统提示词（三场景常量；实现期新增，ADR-008）
├── provider.rs     ← genai 薄封装：配置 → ChatOptions/ChatRequest，流式转发
├── registry.rs     ← 工具注册表：按场景装配子集（Scene 改用 shared::scene，实现期下沉，ADR-008）
└── tools/
    ├── mod.rs      ← builtin 基础包入口（默认工具清单）
    ├── data_tools.rs     ← 数据接入组：数据源列表/表结构/采样/查询（调 data 模块）
    ├── analysis_tools.rs ← 分析组：描述统计/图表配置生成（调 analysis 模块）
    ├── output_tools.rs   ← 产物组：报告/看板写 workspace 约定目录
    └── ack_tools.rs      ← ack 执行组：workspace 文件读写 + JS/Python 沙箱脚本（白名单库）
```

依赖核对（符合 ARCHITECTURE.md 白名单）：`agent → genai(外部 crate) / data / analysis / store / ext / shared`；`Tool` trait 定义于 `shared/tool.rs`（ext 同构实现同一 trait，见 §3.3）；循环不直接 import 任何具体业务实现，只经 `Tool` trait。

> 实现期修订（ADR-008）：`Scene` 从 agent::registry 下沉 `shared/scene.rs`——IPC 入参（shared DTO）
> 与工具装配（agent registry）共用同一枚举，避免"字符串 DTO + agent 层转换"的双份定义。

### 2.2 store 模块（三张表 + llm_config 配置表）

```
src-tauri/src/store/
├── mod.rs
├── migration/           ← SeaORM migration：建表/表结构变更唯一入口（禁手写 DDL，红线 §6）
│   ├── m0001_init.rs    ← project / conversation / message 三张表
│   └── m0002_llm_config.rs ← llm_config 单行配置表（ADR-008 用户决策 1）
└── entities/
    ├── project.rs       ← Project 实体
    ├── conversation.rs  ← Conversation 实体
    ├── message.rs       ← Message 实体
    └── llm_config.rs    ← LlmConfig 实体（单行 id=1：model / base_url / api_key / context_window / temperature）
```

> 实现期修订（ADR-008）：LLM 配置新增 store 配置表（migration m0002），
> service::config 提供 get（无行返回出厂默认）/ save（upsert 校验）；api_key 仅经本表持久化（密钥不落源码红线），
> `context_window` 为 §4.3 压缩阈值的窗口输入来源。

### 2.3 shared 模块（新增 DTO）

跨模块类型（事件、DTO）放 `shared`：`AgentEvent`、`ToolCallDto`、`Scene`（实现期下沉 `shared/scene.rs`）、IPC 入参/出参结构。前端 `types/` 镜像。

## 3. 数据结构

### 3.1 持久层（store，SeaORM 实体草案）

```rust
/// 项目：对应一个本地 workspace 文件夹
pub struct Project {
    pub id: String,          // uuid
    pub name: String,
    pub path: String,        // workspace 文件夹绝对路径（唯一性校验）
    pub created_at: DateTime,
    pub updated_at: DateTime,
}

/// 会话：属于一个 Project
pub struct Conversation {
    pub id: String,
    pub project_id: String,  // → Project.id
    pub title: String,
    pub model: String,       // genai resolver 形式，如 "deepseek:deepseek-chat"
    pub status: String,      // active | archived
    pub created_at: DateTime,
    pub updated_at: DateTime,
}

/// 消息：属于一个 Conversation，seq 保序
pub struct Message {
    pub id: String,
    pub conversation_id: String, // → Conversation.id
    pub seq: i64,                // 会话内单调递增
    pub role: String,            // system | user | assistant | tool | summary（压缩总结）
    pub content: String,         // 文本内容（可为空，纯 tool_calls 消息）
    pub tool_calls: Option<Json>,  // 模型发起的工具调用数组
    pub tool_call_id: Option<String>, // role=tool 时对应的调用 id
    pub status: String,          // complete | truncated（观察结果超限截断标记）
    pub compacted_upto_seq: Option<i64>, // 仅 role=summary：本次压缩覆盖到的最大消息 seq（checkpointer，ADR-009）
    pub created_at: DateTime,
}
```

观察结果以 `role=tool` 消息落库；超长观察结果截断阈值落库（如 16KB），完整内容落 workspace 产物目录、库内存引用。

### 3.2 循环上下文（agent::message，内存态）

```rust
/// 循环内部消息，与 genai ChatMessage 双向转换
pub enum AgentMessage {
    System(String),
    Summary(String), // 上下文压缩总结（ADR-009，重建上下文时作为检查点消息载入）
    User(String),
    Assistant { content: Option<String>, tool_calls: Vec<ToolCall> },
    ToolResult { call_id: String, content: ToolOutput },
}

pub struct ToolCall { pub id: String, pub name: String, pub args: serde_json::Value }
pub struct ToolOutput { pub text: String, pub artifacts: Vec<ArtifactRef> } // artifacts → workspace 文件引用
```

### 3.3 工具抽象（shared::tool）

> 归属修订（ADR-007 实现期决策）：`Tool` 抽象下沉 `shared`（`shared/tool.rs`）而非 agent 内——
> 架构白名单规定 ext 只能依赖 shared，而 ADR-007 要求 ext 把 MCP 工具适配成同一个 Tool 抽象，
> 下沉后 ext 直接实现 trait，零适配层、真同构。

```rust
pub struct ToolDesc {
    pub name: String,
    pub description: String,
    pub parameters: serde_json::Value, // JSON Schema
}

#[async_trait]
pub trait Tool: Send + Sync {
    fn desc(&self) -> &ToolDesc;
    async fn execute(&self, ctx: &ToolContext, args: serde_json::Value) -> Result<ToolOutput>;
}

pub struct ToolContext {
    pub workspace: PathBuf,      // 项目 workspace 路径（不持 store 实体；master loop 落地后按需扩展）
}
```

内置基础包首期清单（围绕最小闭环）：

| 组 | 工具 | 底层 |
|----|------|------|
| 数据接入组 | `list_datasources` / `inspect_schema` / `preview_data` / `query_data` | data 模块 |
| 分析组 | `describe_stats` / `gen_chart_config` | analysis 模块 |
| 产物组 | `save_artifact`（报告/看板 JSON 落盘） | workspace 目录 |
| ack 执行组 | `read_file` / `write_file`（限定 workspace 内，路径规范化防目录穿越）、`run_js` / `run_python`（进程内嵌入式沙箱，禁 shell、禁装包，仅白名单三方库） | 内嵌 JS/Python 解释器 |

MCP 工具：`ext` 提供 `mcp_tool_adapter(server) -> Vec<Arc<dyn Tool>>`，agent 注册表统一装配。

### 3.4 事件流（shared::AgentEvent → Tauri event）

```rust
// 实现期修订（ADR-008）：原 Error 变体并入 LoopFinished{reason: error, message}（终态唯一）；
// ContextCompacted 移至 ADR-009 计划。事件负载均含 conversation_id，按会话隔离主题推送。
pub enum AgentEvent {
    LoopStarted { conversation_id: String, scene: Scene },
    TokenDelta { conversation_id: String, delta: String },      // assistant 文本流式
    ToolCallStarted { conversation_id: String, call: ToolCallDto },
    ToolCallFinished { conversation_id: String, call_id: String, output_summary: String },
    LoopStep { conversation_id: String, step: u32 },            // 第 N 轮迭代
    // ContextCompacted { .. } ← ADR-009 计划登记
    LoopFinished { conversation_id: String, reason: FinishReason, message: String }, // answer | stuck | cancelled | error
}
```

经 `app` 层 `tauri::Emitter` 以 `agent://event/{conversation_id}` 推送；前端 `lib/` 层封装监听（IPC 归口红线）。

## 4. 主循环流程

```rust
pub async fn run_loop(req: LoopRequest) -> Result<LoopOutcome> {
    let mut messages = load_context(&req.conversation_id)?;   // store 读回历史
    let registry = build_registry(&req.scene, &req.project)?; // 场景装配工具子集
    let mut guard = LoopGuard::every(DETECT_EVERY_STEPS);     // 每 20 轮触发死循环检测
    emit(AgentEvent::LoopStarted { .. });

    loop {
        check_cancelled()?;                                   // 轮次/工具边界检查取消
        compactor.maybe_compact(&mut messages, &req.model).await?; // 每轮：估算 token，超阈值触发压缩（§4.3）
        if let Some(prompt) = guard.detect(&messages) {       // 每 20 轮：死循环检测
            messages.push(correction_prompt(prompt));         // 判定死循环 → 注入修正提示词
            guard.reset();                                    // 重置检测基线
        }

        let resp = provider.chat(&req.model, &messages, registry.descriptions()).await?;
        match resp.tool_calls {
            empty => {
                persist_assistant_final(&mut messages, resp.text)?;  // 旁路持久化，失败仅告警
                return finish(Answer);
            }
            calls => {
                persist_assistant(&mut messages, resp.text, &calls)?;
                for call in calls {
                    let output = registry.execute(call, &ctx).await;   // 单工具失败→错误文本回传模型，不炸循环
                    persist_tool_result(&mut messages, call.id, &output)?;
                    emit(ToolCallFinished { .. });
                }
                guard.observe(&messages);                     // 记录信号：调用指纹 / 观察哈希 / 上下文增量
            }
        }
    }
}
```

- 场景（问数/看板/报表）= 场景装配的工具子集 + 场景系统提示，循环代码零分支。
- genai 用法：`Client` + `ChatRequest`（system 每轮注入场景提示）携带 `Tool` 列表；流式订阅 `ChatStreamEvent` 转 `AgentEvent::TokenDelta`。api_key 走 store 用户配置（密钥不落源码红线）。
- 取消：`LoopDeps` 持有 `CancellationToken`，IPC `agent_cancel` 命令触发，循环在轮次边界与模型流中断（provider select!）两处退出；工具执行不加取消（单工具执行时长可控）。
- 控制面不落库（实现期修订，ADR-008）：场景系统提示词每轮经 `ChatRequest.system` 注入、死循环修正提示词仅内存注入——两者是循环控制面而非对话内容，落库会污染用户可见历史并与"scene 随 agent_send 携带、同会话可换场景"冲突；上下文重建后由 guard 重新检测再注入，语义无损。

### 4.1 死循环检测机制（无硬性迭代上限）

- **不设固定最大迭代次数**——合法的多步长任务不被上限误杀。
- `LoopGuard` **每 20 轮执行一次检测**，累计三类信号：连续重复的工具调用指纹（name + args 归一化哈希）、观察结果哈希无变化、上下文有效增量趋零。
- 多信号共同判定为死循环后，**自动注入修正提示词**（方向：总结已有观察、改变策略或直接给出最终答案），重置检测基线继续循环——给模型自纠错机会。
- 兜底：连续 3 次修正注入后仍判定死循环 → 强制终止（`LoopFinished { reason: stuck }`），把已有观察结果摘要返回用户。兜底不是迭代上限：正常任务轮次再多也不会触发。

### 4.2 流式输出设计（"事件流"与流式输出的关系）

**事件流是循环 → 前端的事件通道（承载所有循环事件），其中 `AgentEvent::TokenDelta` 就是逐 token 流式输出的载体**——流式输出是事件流的子集，不是独立机制：

1. **Rust 侧**：`provider.rs` 订阅 genai 流式响应（`ChatStreamEvent`），每个文本增量立即转为 `AgentEvent::TokenDelta`；
2. **IPC 侧**：`app` 层经 `tauri::Emitter` 以 `agent://event/{conversation_id}` 推送（Tauri event 为推送式，前端无需轮询）；
3. **前端侧**：`lib/` 层封装 `listen`（IPC 归口红线），`stores` 把 delta 增量拼接进当前 assistant 消息的渲染状态。

边界约定：

- **只流式 assistant 文本**；tool_calls 参数由模型一次性给出、不流式——前端用 `ToolCallStarted` / `ToolCallFinished` 呈现"调用中/完成"状态。
- **流式期间不逐 token 落库**：delta 只进内存与事件通道，本轮边界（给出最终答案或转入工具调用）时聚合落库，与"持久化是旁路"一致；用户取消时在取消边界把已聚合文本落库，避免丢上下文。
- 观察结果不流式：工具执行完成一次性发 `ToolCallFinished` 并落库。

### 4.3 上下文自动压缩与 checkpointer（ADR-009）

每轮循环对当前 messages 列表做 token 估算，超过阈值触发压缩。

**估算算法**（允许合理高估，零依赖、每轮执行无压力）：

```rust
/// 字符级 token 估算：ASCII 按 3 字符/token（实际约 4），CJK 按 1.5 token/字符，
/// 整体乘 1.1 结构开销系数（JSON / tool_calls 序列化膨胀），方向性高估
pub fn estimate_tokens(messages: &[AgentMessage]) -> u64 {
    let (ascii, cjk) = messages.iter().fold((0u64, 0u64), |(a, c), m| {
        let (ma, mc) = count_chars(m.render_for_estimate()); // 文本 + tool_calls JSON 序列化
        (a + ma, c + mc)
    });
    ((ascii / 3 + cjk * 3 / 2) as f64 * 1.1).ceil() as u64
}
```

**触发与执行**：

1. 阈值 = `min(400_000, 模型上下文窗口 × 0.8)`（窗口大小由用户模型配置提供）——窗口小于 400k 的模型不会撑爆 API 才触发。
2. 估算超阈值 → `compactor.rs` 把 messages（除最近一条用户 prompt）经 genai 发给模型做**压缩总结**：专用压缩提示词要求保留任务目标与约束、已确认的关键数据结论、重要工具调用及观察结果、未完成事项；压缩调用不带工具、不流式，期间前端收到压缩进行中提示。
3. 压缩完成后上下文收敛为**两条消息**：`AgentMessage::Summary(总结文本)` + 最近用户 prompt，循环原地继续，无需重启。

**checkpointer 持久化**（防止重建上下文时重复压缩）：

- 压缩结果以 `role=summary` 消息落库，并记录 `compacted_upto_seq`（本次压缩覆盖到的最大消息 seq）。
- `load_context` 重建规则：取**最新一条 summary** + 其 `compacted_upto_seq` 之后的消息；更早的原始消息保留在库中不删（审计/回放/重新压缩可溯源），只是不再进入上下文。
- 效果：压缩只发生一次，超限会话后续每轮重建直接从检查点续读，不重复跑压缩。

## 5. workspace 文件夹约定

```
<project.path>/                     ← 用户自己选定的文件夹（可已有数据文件）
├── (用户的 Excel/CSV/JSON 等分析数据，data 模块直读，应用不建目录不搬家)
└── .facadata/
    └── outputs/                    ← AI 产物落盘（报告 md/json、看板配置、图表）
```

- 应用只在 project.path 下创建 `.facadata/outputs/` 一个子目录，不触碰用户文件。
- ack 工具包的文件读写与脚本产物同样限定在本文件夹内（含 `.facadata/outputs/`），路径规范化校验防目录穿越。
- 换机器时文件夹带走的是数据与产物；会话记录现阶段在全局库（ADR-006 已知取舍，未来演进双库则迁入 `.facadata/`）。

## 6. IPC command 草案（app 层）

| 命令 | 说明 |
|------|------|
| `project_list` / `project_create` / `project_update` / `project_delete` | 项目 CRUD（create 校验路径存在、建 `.facadata/outputs/`） |
| `conversation_list(project_id)` / `conversation_create` / `conversation_update` / `conversation_delete` | 会话 CRUD |
| `message_list(conversation_id, before_seq, limit)` | 分页拉取消息 |
| `agent_send(conversation_id, text, scene)` | 发送用户消息并启动循环（异步，事件流回传；scene 由前端三态切换携带，实现期用户决策 3——会话表不动、循环零改动） |
| `agent_cancel(conversation_id)` | 取消进行中的循环 |
| `llm_config_get` / `llm_config_save` | LLM 模型配置读取（无配置返回出厂默认）/ upsert 保存（ADR-008 用户决策 1） |

前端经 `src/lib/` 封装调用，`types/` 镜像 DTO。

## 7. 依赖引入（Cargo.toml）

| crate | 用途 |
|-------|------|
| `genai`（锁定 0.7 minor） | 多厂商模型统一接入（Chat/工具调用/流式）；升级需跑全量测试（ADR-008 供应链风险缓解） |
| `tokio-util` | 循环取消令牌（CancellationToken） |
| `futures` | genai ChatStream 消费（StreamExt） |
| `async-trait` | Tool trait 异步执行 |
| `rquickjs`（实现期定版） | JS 沙箱执行（ack 工具包，进程内嵌入式解释器） |
| `pyo3`（实现期定版） | Python 沙箱执行（ack 工具包，受限解释器 + 白名单三方库） |
| `tokio` | 循环异步运行时（tauri 已带；agent 侧 select! 需本 crate 直接依赖） |
| `serde / serde_json` | DTO 与工具参数序列化（已有） |

## 8. 红线核对

- 依赖方向：agent → data/analysis/store/ext/shared 合法；无同层互依
- 分析数据不入库：workspace 数据文件直读，store 只存三张自有表
- DDL 只走 SeaORM migration（`store/migration/`），源码禁手写 SQL DDL（domain-extra-rule.md §6，config 已挂 FAIL 检测）
- ack 沙箱：禁 bash/shell、禁包管理器安装、脚本仅限内置白名单三方库、文件访问限定 workspace 内
- IPC 归口：前端仅经 `lib/`；Rust 侧唯一入口 `app`
- 密钥：api_key 存 store 用户配置，不落源码
- 无硬编码 SQL：三张表走 SeaORM（循环运行时由模型动态生成 SQL 属豁免场景，走 data 模块）

# 步骤 08：app 层接线（LoopManager + agent IPC + 事件推送）

> 文件：`src-tauri/src/app/agent.rs`、`src-tauri/src/app/mod.rs`、`src-tauri/src/lib.rs`
> 依赖：[步骤 02](./02-store-llm-config.md)（config 服务）、[步骤 07](./07-agent-loop.md)（run_loop）、[步骤 01](./01-shared-agent-types.md)（DTO / AgentBusy）

---

## 目标

app 层新增 agent IPC 桥接：`agent_send`（落库用户消息 → 后台 spawn run_loop → 立即返回）、`agent_cancel`（触发取消令牌）、`llm_config_get` / `llm_config_save`；事件经 `tauri::Emitter` 推送 `agent://event/{conversation_id}`；LoopManager 管理会话级运行态与取消令牌。

---

## 模块结构

```
src-tauri/src/app/
├── mod.rs       ← 扩展：pub mod agent; 转发调用
├── agent.rs     ← [新] LoopManager + 4 个 tauri command
└── lib.rs       ← 扩展：.manage(LoopManager::default()) + invoke_handler 登记 4 命令
```

---

## 核心定义

```rust
/// 会话级运行态：conversation_id → 取消令牌（同一会话同时至多一个循环）
#[derive(Default)]
pub struct LoopManager {
    running: std::sync::Mutex<HashMap<String, CancellationToken>>,
}

impl LoopManager {
    /// 注册新循环；目标会话已在运行 → Err(AppError::AgentBusy(conversation_id))
    fn register(&self, conversation_id: &str) -> Result<CancellationToken, AppError>;
    /// 循环结束（任何终态）后移除令牌
    fn unregister(&self, conversation_id: &str);
    /// 取令牌（agent_cancel 用）；无运行中循环 → None
    fn token_of(&self, conversation_id: &str) -> Option<CancellationToken>;
}

/// 发送用户消息并启动循环（异步后台执行，过程与结果经事件流回传）：
/// 1) 校验会话存在（NotFound）
/// 2) LoopManager::register（重复发送 → AgentBusy）
/// 3) 落库用户消息：store::service::message::append_user_message
/// 4) tauri::async_runtime::spawn(run_loop(LoopRequest, LoopDeps))：
///    注意 State<Db> 不能移入 spawn 任务——spawn 前克隆连接（DatabaseConnection 可 Clone）：
///    deps.db = db.inner().0.clone()
///    emit 闭包 = |ev| app.emit(&format!("agent://event/{conversation_id}"), ev)
///    任务内任何路径结束（含 Err）时 unregister —— 用运行完成回调保证不泄漏令牌
/// 5) 返回 AgentSendOutput { conversation_id, user_message }
#[tauri::command]
pub async fn agent_send(
    db: State<'_, Db>,
    manager: State<'_, LoopManager>,
    app: tauri::AppHandle,
    input: dto::AgentSendInput,
) -> CmdResult<dto::AgentSendOutput>;

/// 取消进行中的循环：令牌 cancel() 即返回（循环在边界自行收尾落库并发 LoopFinished）；
/// 无运行中循环 → NotFound("会话无进行中的任务")
#[tauri::command]
pub async fn agent_cancel(manager: State<'_, LoopManager>, conversation_id: String) -> CmdResult<()>;

/// 读取 LLM 配置（无配置返回出厂默认）
#[tauri::command]
pub async fn llm_config_get(db: State<'_, Db>) -> CmdResult<dto::LlmConfigDto>;

/// 保存 LLM 配置（upsert；校验失败 InvalidArgs）
#[tauri::command]
pub async fn llm_config_save(db: State<'_, Db>, input: dto::SaveLlmConfigInput) -> CmdResult<dto::LlmConfigDto>;
```

### lib.rs 扩展

```rust
.manage(app::agent::LoopManager::default())
// invoke_handler 追加：
//   app::agent::agent_send, app::agent::agent_cancel,
//   app::agent::llm_config_get, app::agent::llm_config_save,
```

---

## 调用关系

```
前端 lib/agent.ts（步骤 09）
   │ invoke / listen
   ▼
app::agent（IPC 唯一入口）
   ├─ agent_send ─┬─▶ store::service::message::append_user_message（用户消息落库）
   │              ├─▶ LoopManager::register / unregister
   │              └─▶ spawn run_loop ──emit──▶ tauri::Emitter::emit("agent://event/{cid}", AgentEvent)
   ├─ agent_cancel ──▶ LoopManager::token_of ──▶ CancellationToken::cancel()
   ├─ llm_config_get ──▶ store::service::config::get
   └─ llm_config_save ─▶ store::service::config::save
```

---

## 设计要点

1. **业务逻辑不进 app 层**：app 只做校验（会话存在、无并发循环）、转发（append_user_message / run_loop / config 服务）与 DTO 组装——本层零循环逻辑，与既有 command 风格一致（"只做转发、校验与 DTO 转换"）。
2. **register 成功才算占用**：AgentBusy 判定在落库之前——并发发送第二次请求时不产生第二条用户消息（避免 UI 出现两条消息但只有一个循环响应的错乱）。register → 落库 → spawn 全部成功后才返回；spawn 失败（极少）时 unregister 兜底。
3. **事件主题按会话隔离**：`agent://event/{conversation_id}` 前端按当前会话订阅，多会话并行运行的事件互不串扰（单用户端侧也可能多窗口/多会话切换）；payload 是完整 AgentEvent，无需二次过滤。
4. **agent_cancel 是"信号"不是"等待"**：cancel() 立即返回，循环在取消边界（轮次入口 / 流中断）自行收尾——等待终态会把 IPC 拉成长请求，违背事件流设计；前端以 LoopFinished{reason: cancelled} 为准更新 UI。
5. **令牌清理挂在循环任务尾部**：run_loop 的所有路径（Ok / Err / panic 之外）都以 emit LoopFinished 收尾，spawn 任务在 emit 后 unregister；用任务级收尾而非 Drop，保证语义显式可测。
6. **Mutex 用 std 不用 tokio**：register/unregister 是瞬时字典操作，无跨 await 持锁——std::sync::Mutex 足够且避免 tokio 锁的额外开销；锁内不 await（红线级习惯）。

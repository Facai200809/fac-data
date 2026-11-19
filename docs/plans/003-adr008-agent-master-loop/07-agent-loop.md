# 步骤 07：agent ReAct 主循环（run_loop）

> 文件：`src-tauri/src/agent/react_loop.rs`、`src-tauri/src/agent/mod.rs`
> 依赖：[步骤 04](./04-agent-context.md)（AgentMessage / load_context / prompts）、[步骤 05](./05-agent-provider.md)（LoopProvider）、[步骤 06](./06-agent-loop-guard.md)（LoopGuard）、[步骤 03](./03-store-message-extend.md)（旁路落库）、[步骤 01](./01-shared-agent-types.md)（AgentEvent / Scene）

---

## 目标

实现项目唯一 ReAct 主循环：轮次推进、取消检查（轮次边界 + 流中断）、事件发射、工具执行、旁路持久化，直到产出最终答案 / 兜底终止 / 取消 / 错误。三场景共用本循环，差异只在工具集（registry 装配）与系统提示（prompts）。

---

## 模块结构

```
src-tauri/src/agent/
├── mod.rs       ← 扩展：pub mod react_loop;（app 门面导出 run_loop / LoopRequest / LoopDeps）
└── react_loop.rs← [新] LoopRequest / LoopDeps / run_loop（loop 是 Rust 关键字，模块名避让）
```

---

## 核心定义

```rust
/// 循环请求（用户消息已由 app 层先落库，run_loop 经 load_context 读到它）
pub struct LoopRequest {
    pub conversation_id: String,
    pub scene: Scene,
    /// 项目 workspace 绝对路径（工具执行上下文）
    pub workspace: PathBuf,
}

/// 循环依赖（app 组装注入；agent 不感知 tauri）
pub struct LoopDeps {
    pub db: DatabaseConnection,
    /// 事件出口：app 侧接 Tauri Emitter（agent://event/{conversation_id}）
    pub emit: Arc<dyn Fn(AgentEvent) + Send + Sync>,
    /// 取消令牌：app 层 agent_cancel 触发
    pub cancel: CancellationToken,
}

/// 执行主循环。正常返回 Ok(())；所有终态经 AgentEvent::LoopFinished 传达（含错误）。
/// 返回 Err 仅限循环自身的意外失败（如配置读取失败——此时也先 emit LoopFinished{error} 再返回）。
pub async fn run_loop(req: LoopRequest, deps: LoopDeps) -> Result<(), AppError>;
```

### run_loop 流程（设计文档 §4 落地，含 ADR-008 修订：无硬上限 + 20 轮检测）

```rust
async fn run_loop(req: LoopRequest, deps: LoopDeps) -> Result<(), AppError> {
    let cfg = store::service::config::get(&deps.db).await?;          // 失败 → emit error 后向上 Err
    let registry = ToolRegistry::build(req.scene, vec![])?;          // extra 留空：MCP 真实接入另立计划
    let mut messages = load_context(&deps.db, &req.conversation_id).await?;
    let ctx = ToolContext { workspace: req.workspace.clone() };
    let provider = LoopProvider::new()?;
    let mut guard = LoopGuard::new();
    let system = system_prompt(req.scene);
    emit(AgentEvent::LoopStarted { conversation_id, scene });

    let mut step: u32 = 1;
    loop {
        // ── 取消边界 1：轮次入口 ──
        if deps.cancel.is_cancelled() { finish(Cancelled, "已取消"); return Ok(()); }

        // ── 死循环检测（每 20 轮；先查兜底再注入）──
        if guard.should_detect(step) {
            if let Some(prompt) = guard.detect(&messages) {
                if guard.should_terminate() {
                    finish(Stuck, 最近观察结果摘要(messages));       // 设计文档：已有观察摘要返回用户
                    return Ok(());
                }
                messages.push(AgentMessage::User(prompt.to_string())); // 仅内存，不落库
                guard.reset();
            }
        }
        emit(AgentEvent::LoopStep { conversation_id, step });

        // ── 模型调用（流式；TokenDelta 即时转发）──
        let cid = req.conversation_id.clone();
        let emit_delta = move |d: &str| emit(AgentEvent::TokenDelta { conversation_id: cid, delta: d.into() });
        let turn = provider.chat_turn(&cfg, &system, &messages, &registry.descriptions(),
                                      &emit_delta, &deps.cancel).await?;
        match turn {
            // ── 取消边界 2：流中断 ──
            TurnResult::Cancelled { partial_text, .. } => {
                if !partial_text.is_empty() {
                    // 旁路落库：失败仅 warn，不改变取消路径
                    append_assistant_message(db, cid, &partial_text, None).await
                        .inspect_err(warn);
                }
                finish(Cancelled, "已取消"); return Ok(());
            }
            TurnResult::Completed(t) if t.tool_calls.is_empty() => {
                // ── 终态：最终答案 ──
                append_assistant_message(db, cid, &t.text, None).await.inspect_err(warn);
                finish(Answer, String::new()); return Ok(());
            }
            TurnResult::Completed(t) => {
                // ── ReAct 行动：assistant（含 tool_calls）落库 → 逐个执行工具 → 观察落库 ──
                let calls_json = serde_json::to_value(&t.tool_calls_as_dto());   // ToolCallDto 形状
                append_assistant_message(db, cid, &t.text, Some(calls_json)).await.inspect_err(warn);
                for call in t.tool_calls {
                    emit(AgentEvent::ToolCallStarted { conversation_id, call: dto_of(&call) });
                    // 单工具失败 → 错误文本作观察回传模型自纠，不炸循环（ADR-007 registry 语义）
                    let output = registry.execute(&ctx, &call.name, call.args).await
                        .unwrap_or_else(|e| ToolOutput::text_only(format!("工具执行失败: {e}")));
                    let saved = append_tool_message(db, cid, &call.id, &output.text).await.inspect_err(warn);
                    emit(AgentEvent::ToolCallFinished {
                        conversation_id, call_id: call.id,
                        output_summary: summarize(&output.text),      // 摘要（截断 200 字符）
                    });
                    let _ = saved; // 落库失败仅告警（旁路语义）
                }
                guard.observe(&messages);
            }
        }
        step += 1;
    }
}
```

辅助：`finish(reason, message)` = emit `LoopFinished` 后结束；`summarize` 取前 200 字符。

---

## 调用关系

```
app::agent::agent_send（步骤 08）
    └─▶ spawn ─▶ run_loop(req, deps)
            ├─▶ store::service::config::get          （模型配置）
            ├─▶ agent::message::load_context         （历史重建，含刚落库的用户消息）
            ├─▶ agent::registry::ToolRegistry::build （场景装配）
            ├─▶ agent::prompts::system_prompt        （场景提示）
            ├─▶ agent::provider::LoopProvider::chat_turn（每轮模型调用，on_delta→emit）
            ├─▶ agent::registry::ToolRegistry::execute（工具执行，ToolContext{workspace}）
            ├─▶ store::service::message::append_assistant_message / append_tool_message（旁路落库）
            ├─▶ agent::loop_guard::LoopGuard::observe / detect / reset / should_terminate
            └─▶ deps.emit ──▶ app::agent ──▶ tauri emit agent://event/{conversation_id}
```

---

## 设计要点

1. **循环零场景分支**：scene 只影响 `ToolRegistry::build(scene, _)` 与 `system_prompt(scene)` 两处入参——ADR-008"三场景 = 同一循环"的核心验证点；未来加场景 = 加一组工具 + 一段提示词，本文件不动。
2. **事件出口是回调而非 tauri 依赖**：`Arc<dyn Fn(AgentEvent)>` 让 agent 不 import tauri（依赖方向：agent 只到 shared/store，架构红线 `agent → app` 禁止）；tauri::Emitter 接线归 app（步骤 08）。emit 闭包失败不影响循环（Emitter 推送不返回 Result 语义）。
3. **旁路持久化失败仅告警**（`inspect_err(warn)`）：落库是增强（历史可回放），不是循环正确性的前提——落库炸掉循环会让用户看着流式中断更困惑。取舍：落库失败的那条消息不进上下文重建（list_all 读不到），下一轮模型少看到一条中间产物，行为可接受且不崩溃。
4. **取消是两段式的**：轮次入口检查（token.is_cancelled）+ 流中断（provider select!）——前者覆盖"工具执行完、下轮开始前"的窗口，后者覆盖长等待模型响应。工具执行本身不加取消（单工具执行时长可控，数据查询毫秒级；中途杀查询反而留脏状态）。
5. **工具失败不炸循环**：registry.execute 的 Err 转成"工具执行失败: …"文本作为观察消息回传——模型看到错误描述可以换参数重试或换策略，这是 ReAct 自纠错的常规输入（与 registry 契约 `tool.registry.unknown-name` 的自纠语义一致）。
6. **stuck 摘要返回**：兜底终止时把最近若干条工具观察摘要放进 LoopFinished.message——用户看到的是"模型已经做到哪一步"而非裸失败（ADR-008：把兜底和自纠错分开的最终兜底）。
7. **guard 检测在模型调用前**：检测命中即注入修正提示词，下一轮模型请求立即携带——不让模型再跑一轮无谓调用后才被纠正。

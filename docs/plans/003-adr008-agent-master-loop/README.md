# 计划 003：智能体执行架构（master loop + genai 模型接入 + 事件流）（ADR-008）

> 决策依据：`decisions/008-agent-master-loop.md`
> 设计依据：`docs/design/ai-foundation.md` §1/§2.1/§3.2/§3.4/§4/§4.1/§4.2/§6/§7

## 目标

落地 ADR-008：agent 模块内**单一 ReAct 主循环**（思考 → 工具调用 → 观察 → 循环，直到最终答案），模型接入引入 **genai 0.7**（不自建 Provider trait），循环过程以**事件流**（token 增量 / 工具状态 / 状态变更）经 app 层 Tauri event 推送到前端，用户可中途取消；**每 20 轮死循环检测**（多信号共判 → 注入修正提示词 → 连续 3 次无效才强制终止，无硬性迭代上限）。场景（问数/看板/报表）= 同一循环 + 不同工具集与系统提示，循环代码零分支。

**范围边界**：不实现上下文压缩（ADR-009，`compacted_upto_seq`/summary 仅预留不写入）、ack 沙箱执行、MCP 真实连接（registry extra 入参留空待真实 MCP 接入计划）、模型多选切换 UI（一期单模型配置）。

**用户决策记录**（计划前 AskUserQuestion 确认）：

1. **LLM 配置本计划新增 store 配置表**（migration m0002：model / base_url / api_key / context_window / temperature），app 层出 `llm_config_get` / `llm_config_save` IPC——符合 coding-rule §5（LLM 配置经 store 持久化，密钥不落源码）
2. **前端端到端闭环**：lib/agent.ts 事件监听封装 + chat store 扩展 + 聊天页流式渲染/工具状态/取消按钮 + 设置页模型配置表单，与计划 001（前端适配同批落地）口径一致
3. **scene 由 `agent_send` 入参携带**（前端三态切换），会话表不动、循环零改动

**验证命令**：

```bash
cargo check --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml --lib
cargo test --manifest-path src-tauri/Cargo.toml   # 含集成测试（tests/）
npm run build && npm test
python .agents/skills/facai-selfcheck/scripts/selfcheck.py
```

## 架构总览

```
src-tauri/src/
├── shared/
│   ├── mod.rs              ← 扩展：导出 scene / dto::agent
│   ├── error.rs            ← 扩展：新增 AgentBusy 变体
│   ├── scene.rs            ← [新] Scene 枚举（从 agent::registry 下沉：IPC DTO 与工具装配共用）
│   ├── tool.rs             ← 不变（ToolContext 仅 workspace，本期不扩）
│   └── dto/
│       └── agent.rs        ← [新] AgentEvent 事件协议 / AgentSendInput·Output / ToolCallDto
│                              / FinishReason / LlmConfigDto / SaveLlmConfigInput
├── store/
│   ├── migration/
│   │   ├── mod.rs          ← 扩展：登记 m0002
│   │   └── m0002_llm_config.rs ← [新] llm_config 单行配置表（红线 §6：DDL 只走 migration）
│   ├── entities/
│   │   ├── mod.rs          ← 扩展：导出 llm_config
│   │   └── llm_config.rs   ← [新] 配置实体
│   └── service/
│       ├── mod.rs          ← 扩展：常量（DEFAULT_CONTEXT_WINDOW）+ 导出 config
│       ├── config.rs       ← [新] LLM 配置读取（无行返回默认）/ upsert 保存
│       └── message.rs      ← 扩展：append_with_role 归一 + append_assistant_message
│                              / append_tool_message（16KB 截断）/ list_all（历史载入）
├── agent/
│   ├── mod.rs              ← 扩展：导出 loop 门面（run_loop 对 app 暴露）
│   ├── registry.rs         ← 修订：Scene 改用 shared::scene（删除本地定义）
│   ├── message.rs          ← [新] 循环上下文消息 AgentMessage + genai ChatMessage 互转 + load_context
│   ├── prompts.rs          ← [新] 场景系统提示词（三场景常量）
│   ├── provider.rs         ← [新] genai 薄封装：配置→请求构造，流式消费→ChatTurn，取消中断
│   ├── loop_guard.rs       ← [新] 死循环检测守护器：20 轮/次，三信号共判→修正注入→3 次兜底
│   ├── react_loop.rs       ← [新] ReAct 主循环 run_loop（唯一循环实现；loop 是关键字故不叫 loop.rs）
│   └── tools/              ← 不变
└── app/
    ├── mod.rs              ← 扩展：注册 agent_* / llm_config_* 命令
    ├── agent.rs            ← [新] LoopManager（会话→取消令牌表）+ agent_send / agent_cancel
    │                          + llm_config_get / llm_config_save + 事件推送（tauri::Emitter）
    └── lib.rs              ← 扩展：manage(LoopManager) + invoke_handler 登记

src-tauri/tests/            ← 集成测试
├── common/mod.rs           ← 复用（测试 fixture workspace）
├── agent_loop_guard.rs     ← [新] 守护器信号判定 / 修正注入 / 兜底终止
└── agent_message_convert.rs← [新] AgentMessage ↔ genai 互转 + 历史载入重建

src/                        ← 前端（端到端闭环）
├── types/agent.ts          ← [新] AgentEvent 可辨识联合 / Scene / FinishReason / LlmConfig 镜像
├── lib/agent.ts            ← [新] sendAgentMessage / cancelAgent / listenAgentEvents
│                              / getLlmConfig / saveLlmConfig（IPC 归口红线）
├── stores/chat.ts          ← 扩展：运行态（流式缓冲/工具状态/running）+ 事件处理 + scene 三态
├── pages/chat.tsx          ← 扩展：流式气泡 / 工具调用状态 / 取消按钮 / scene 切换
└── pages/settings.tsx      ← 扩展：模型配置表单（model 必填校验）
```

## 步骤索引

| 步骤 | 文件 | 内容摘要 | 依赖 |
|------|------|----------|------|
| 01 | [01-shared-agent-types.md](./01-shared-agent-types.md) | Cargo 依赖（genai/tokio-util/futures）+ Scene 下沉 + AgentEvent 事件协议 DTO + AppError::AgentBusy | 无 |
| 02 | [02-store-llm-config.md](./02-store-llm-config.md) | store：m0002 llm_config 表 + 实体 + config 服务（get 默认值 / save upsert） | 01 |
| 03 | [03-store-message-extend.md](./03-store-message-extend.md) | store：消息服务扩展（assistant/tool 落库 + 16KB 截断 + list_all） | 无（与 02 可并行） |
| 04 | [04-agent-context.md](./04-agent-context.md) | agent：AgentMessage 上下文模型 + genai 互转 + load_context + 场景提示词 | 03 |
| 05 | [05-agent-provider.md](./05-agent-provider.md) | agent：genai 薄封装（请求构造 / 流式消费 / 取消中断） | 01, 02（与 04/06 可并行） |
| 06 | [06-agent-loop-guard.md](./06-agent-loop-guard.md) | agent：LoopGuard 死循环检测（三信号共判 + 修正提示词 + 兜底终止） | 04 |
| 07 | [07-agent-loop.md](./07-agent-loop.md) | agent：run_loop 主循环（轮次推进 / 取消边界 / 旁路持久化 / 事件发射） | 04, 05, 06 |
| 08 | [08-app-wiring.md](./08-app-wiring.md) | app：LoopManager + agent_send / agent_cancel + llm_config IPC + 事件推送 | 02, 07 |
| 09 | [09-frontend-wiring.md](./09-frontend-wiring.md) | 前端：types/lib 封装 + chat store 运行态 + 聊天页流式 UI + 设置页配置表单 | 08 |
| 10 | [10-contract-acceptance.md](./10-contract-acceptance.md) | 契约登记（agent/store spec）+ 设计文档同步修订 + 全量验收 | 09 |

## 依赖关系图

```
01 shared 类型+依赖 ──┬─▶ 02 store 配置表 ────────────────────────┐
                      │                                           ├─▶ 08 app 接线 ─▶ 09 前端 ─▶ 10 契约+验收
                      └─▶ 03 store 消息扩展 ─▶ 04 agent 上下文 ─┬─▶ 06 loop_guard ─┐
                                                                │                   ├─▶ 07 run_loop ─┘
                                                                └─▶ 05 genai provider ─┘
（02 与 03 可并行；05 仅依赖 01+02，与 04/06 可并行）
```

## 约定（继承 coding-rule.md / domain-extra-rule.md）

- **依赖方向**：`agent → genai(外部 crate) / data / analysis / store / ext / shared` 合法；`shared` 零模块依赖（Scene/AgentEvent/DTO 落 shared 是"跨层共享领域类型放共享层"的合规落点）；agent 循环不直接 import tauri——事件出口为 `Arc<dyn Fn(AgentEvent)>` 回调，tauri emit 接线归 app。
- **同层禁互依**：data/analysis/store/ext 无新增互依；agent 调 store 公开服务面（service 门面）落库，实体类型不出 store 边界。
- **错误处理**：统一 `AppError`，`?` 传播；新增 AgentBusy 变体与既有变体同规格；业务代码禁 unwrap/expect/panic。
- **密钥红线**：api_key 只存 store（SQLite）与用户配置输入路径，日志禁输出 api_key 与用户消息正文。
- **DDL 红线**：llm_config 建表只走 `store/migration/m0002`，禁手写 DDL 字符串。
- **序列化**：对外结构统一 `#[serde(rename_all = "camelCase")]`；AgentEvent 用 `tag = "type"` 可辨识联合，前端 types/agent.ts 镜像。
- **测试归口**：单元测试内联 `#[cfg(test)]`；跨模块链路（guard 信号、消息互转、历史重建）放 `src-tauri/tests/`；前端 vitest 同目录。
- **注释**：公开 API 中文文档注释（Rust `///`，TS JSDoc）。
- **genai 版本锁定**：`genai = "0.7"` 锁定 minor（ADR-008 负面后果缓解）；升级需跑全量测试。

# 步骤 10：契约登记 + 设计文档同步 + 全量验收

> 文件：`spec/agent-contract.md`、`spec/store-contract.md`、`docs/design/ai-foundation.md`、`.agents/pipeline.config.yaml`（如需）
> 依赖：[步骤 09](./09-frontend-wiring.md)

---

## 目标

把 ADR-008 落地产生的行为契约登记进 spec/，同步设计文档的实现期修订，跑全量验收闭环。

---

## 模块结构

```
spec/
├── agent-contract.md    ← 扩展：主循环 / 事件协议 / 取消 / 守护器 / 旁路落库契约登记
├── store-contract.md    ← 扩展：llm_config / assistant·tool 消息追加 / 截断 / list_all 契约登记
docs/design/
└── ai-foundation.md     ← 修订：实现期决策回写（见下）
```

---

## 契约登记清单

### spec/agent-contract.md（同时替换既有"待实现后登记"占位行）

| 标识符 | 描述 |
|--------|------|
| `loop.react-single-loop` | 智能体仅一条 ReAct 主循环（run_loop）：思考 → 工具调用 → 观察 → 循环，直到产出最终答案；三场景差异只体现在工具集装配与系统提示词，循环代码零场景分支 |
| `loop.event-protocol` | 循环过程以 AgentEvent 事件流输出（loopStarted / loopStep / tokenDelta / toolCallStarted / toolCallFinished / loopFinished），经 app 以 Tauri event 主题 `agent://event/{conversation_id}` 推送；终态唯一（loopFinished，reason: answer/stuck/cancelled/error） |
| `loop.stream-boundary` | 只流式 assistant 文本（tokenDelta）；tool_calls 不流式（toolCallStarted/Finished 呈现状态）；流式文本不逐 token 落库，轮次边界聚合落库 |
| `loop.cancel` | 取消经 CancellationToken 在轮次入口与模型流中断两处生效；取消时已聚合的流式文本落库（保留上下文），终态 reason=cancelled；agent_cancel 信号式返回，不等终态 |
| `loop.guard` | 无硬性迭代上限；每 20 轮死循环检测，三信号共判（调用指纹连续重复 ≥3、观察哈希连续重复 ≥3、上下文增量 <256 字符）；判定后注入修正提示词（仅内存不落库）并重置基线；连续 3 次修正无效 → 终止（reason=stuck，message 携带最近观察摘要） |
| `loop.persist-bypass` | assistant / tool 消息旁路落库：单工具失败以错误文本作观察回传模型不炸循环；落库失败仅 warn 日志不中断循环 |
| `loop.scene-prompt` | 场景系统提示词每轮经 ChatRequest.system 注入，不落库；修正提示词同为控制面，不落库 |

### spec/store-contract.md（追加，沿用既有表格风格）

| 标识符 | 描述 |
|--------|------|
| `llm.config-singleton` | llm_config 单行（id=1）：get 无行返回出厂默认（DEFAULT_MODEL / DEFAULT_CONTEXT_WINDOW，不落库）；save 为 upsert，校验 model 非空 / context_window>0 / temperature∈[0,2]，违规 InvalidArgs |
| `llm.config-migration` | llm_config 建表仅经 migration m0002（DDL 红线 §6） |
| `message.append-assistant` | append_assistant_message：content 允许空串（纯 tool_calls 消息），tool_calls 以 ToolCallDto 形状 JSON 落库；seq 沿用事务内 max+1 规则并更新会话 updated_at |
| `message.append-tool-truncated` | append_tool_message：tool_call_id 非空校验；content 超 16KB 按 UTF-8 字符边界截断并置 status=truncated |
| `message.list-all` | list_all 全量返回会话消息（seq 升序），供循环历史重建；ADR-009 上线后内部改走 checkpointer 规则，签名不变 |

### docs/design/ai-foundation.md 修订（实现期决策回写，不改决策本身）

1. `AgentEvent`：`Error` 变体并入 `LoopFinished { reason: error, message }`（终态唯一）；`ContextCompacted` 移至 ADR-009 计划。
2. `Scene` 下沉 `shared/scene.rs`（IPC DTO 与 registry 共用），设计文档 §2.1 的 agent 内定位修订标注。
3. 修正提示词 / 场景系统提示词为循环控制面，不落库（§4 补充）。
4. IPC 草案表补充 `agent_send` 携带 `scene` 入参（用户决策 3）。
5. LLM 配置表结构（§4.3 窗口输入来源：llm_config.context_window）登记。

### pipeline.config.yaml

确认 `spec_mapping` 已覆盖 agent / store（ADR-006/007 已登记，无需新增目录）；如 domain_checks 需要为 `agent://event` 前缀新增检测（防止前端绕过 lib 直接 listen），在此登记。

---

## 全量验收

```bash
cargo check --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml --lib
cargo test --manifest-path src-tauri/Cargo.toml
npm run build
npm test
python .agents/skills/facai-selfcheck/scripts/selfcheck.py
```

**端到端冒烟清单**（dev 运行，人工验证）：

1. 设置页保存模型配置（model + api_key），保存后回读一致
2. 聊天页选 scene=问数，发送问题 → 用户消息上屏、流式气泡逐步渲染、loopFinished(answer) 后消息区与服务端一致
3. 触发一次数据分析（如"预览 xxx 文件前 5 行"）→ 工具状态行出现"调用中 → 完成 + 摘要"
4. 长循环中点停止 → 立即停止流式、已生成文本保留、终态 cancelled
5. 同会话连发第二条消息（运行中）→ 提示"智能体任务进行中"（agent_busy）
6. 切换 scene=看板 发送 → 模型使用产物工具（save_artifact），问数场景无该工具

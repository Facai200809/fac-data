# 步骤 09：前端接线（types / lib / stores / 聊天页 / 设置页）

> 文件：`src/types/agent.ts`、`src/lib/agent.ts`、`src/stores/chat.ts`、`src/pages/chat.tsx`、`src/pages/settings.tsx`
> 依赖：[步骤 08](./08-app-wiring.md)（IPC 命令与事件主题就绪）、[步骤 01](./01-shared-agent-types.md)（DTO 镜像依据）

---

## 目标

前端端到端闭环（用户决策 2）：types 镜像事件协议；lib 归口 IPC 与事件监听；chat store 增加运行态（流式缓冲 / 工具状态 / running）；聊天页流式渲染、工具调用状态、取消按钮与 scene 三态切换；设置页模型配置表单。

---

## 模块结构

```
src/
├── types/agent.ts        ← [新] AgentEvent / Scene / FinishReason / ToolCallInfo / LlmConfig 镜像
├── lib/agent.ts          ← [新] IPC 归口（invoke + listen 只在本层）
├── stores/chat.ts        ← 扩展：运行态 + 事件处理 + scene；sendMessage 改走 agent_send
├── pages/chat.tsx        ← 扩展：流式气泡 / 工具状态行 / 取消按钮 / scene 切换
└── pages/settings.tsx    ← 扩展：模型配置卡片表单
```

---

## 核心定义

### types/agent.ts（shared::dto::agent 的 TS 镜像，字段名 camelCase 对齐 serde）

```ts
/** 会话场景（与 Rust shared::scene::Scene 对齐） */
export type Scene = "ask" | "dashboard" | "report";

/** 循环结束原因 */
export type FinishReason = "answer" | "stuck" | "cancelled" | "error";

/** 工具调用信息（事件负载） */
export interface ToolCallInfo { id: string; name: string; args: unknown }

/** 循环事件可辨识联合（serde tag = "type"） */
export type AgentEvent =
  | { type: "loopStarted"; conversationId: string; scene: Scene }
  | { type: "loopStep"; conversationId: string; step: number }
  | { type: "tokenDelta"; conversationId: string; delta: string }
  | { type: "toolCallStarted"; conversationId: string; call: ToolCallInfo }
  | { type: "toolCallFinished"; conversationId: string; callId: string; outputSummary: string }
  | { type: "loopFinished"; conversationId: string; reason: FinishReason; message: string };

/** LLM 模型配置 */
export interface LlmConfig {
  model: string; baseUrl: string | null; apiKey: string | null;
  contextWindow: number; temperature: number | null; updatedAt: string;
}
export interface SaveLlmConfigInput {
  model: string; baseUrl?: string | null; apiKey?: string | null;
  contextWindow?: number; temperature?: number | null;
}

/** agent_send 出参：用户消息已落库、循环已在后台启动 */
export interface AgentSendOutput { conversationId: string; userMessage: MessageDto }
```

### lib/agent.ts（IPC 归口红线：invoke/listen 只在本层出现）

```ts
/** 发送用户消息并启动智能体循环（后台执行，事件流回传） */
export function sendAgentMessage(input: { conversationId: string; text: string; scene: Scene }): Promise<AgentSendOutput>;
/** 取消进行中的循环（信号式；终态以 loopFinished 事件为准） */
export function cancelAgent(conversationId: string): Promise<void>;
/** 订阅指定会话的循环事件流；返回 unlisten 清理函数 */
export function listenAgentEvents(conversationId: string, handler: (ev: AgentEvent) => void): Promise<UnlistenFn>;
/** 读取 / 保存 LLM 模型配置 */
export function getLlmConfig(): Promise<LlmConfig>;
export function saveLlmConfig(input: SaveLlmConfigInput): Promise<LlmConfig>;
// listen 来自 @tauri-apps/api/event；错误包装复用 lib/chat.ts 的 call 风格（语义化 Error）
```

### stores/chat.ts 扩展（zustand，运行态与对话态合并管理，避免两套状态副本）

```ts
/** 单会话循环运行态 */
export interface AgentRunState {
  running: boolean;
  /** 流式中的 assistant 文本缓冲（LoopFinished 后并入 messages 或重拉） */
  streamingText: string;
  /** 进行中的工具调用（toolCallStarted 入列，toolCallFinished 移出并记入 done） */
  activeToolCalls: ToolCallInfo[];
  /** 已完成工具调用的摘要列表（渲染"工具状态行"） */
  doneToolCalls: { name: string; summary: string }[];
}

interface ChatState {
  // ... 既有字段不变 ...
  activeScene: Scene;                                   // 三态切换（问数/看板/报表）
  runs: Record<string, AgentRunState>;                  // conversationId → 运行态
  /** 切换场景 */
  setScene: (scene: Scene) => void;
  /** 事件监听懒挂载：会话首次选中时订阅该会话事件流（unlisten 存模块级 Map） */
  ensureListener: (conversationId: string) => void;
  /** 事件处理：tokenDelta 追加缓冲 / toolCallStarted·Finished 更新列表 / loopFinished 收尾 */
  handleAgentEvent: (ev: AgentEvent) => void;
  /** 取消当前会话循环 */
  cancelRun: (conversationId: string) => void;
}
```

`sendMessage` 改造要点：
- 移除"占位回复"逻辑（现有实现）；乐观插入用户消息后调 `sendAgentMessage`；
- `loopFinished` 收尾：reason=answer → 以服务端为准重拉 `listMessages` 替换本地（落库消息含 tool_calls 形态，简单可靠）；reason=cancelled → 保留 streamingText 并标记中断；reason=error/stuck → error 状态提示 message；统一 running=false 并清空 activeToolCalls。

### pages/chat.tsx 扩展（编码前先读现状，以下为交互要求清单）

- 消息渲染：user / assistant 沿用现有气泡；assistant 消息的 `toolCalls` 字段渲染工具状态行（名称 + 摘要，shadcn 既有基础组件组合）。
- 运行态渲染：runs[cid].running 时在消息流尾部追加"流式气泡"（streamingText）与进行中工具调用行（loading 态）。
- 取消按钮：running 时输入区发送按钮切换为"停止"（shadcn Button + 项目 Tooltip 规范），点击调 `cancelRun`。
- scene 切换：输入区上方三态选择（问数 / 看板 / 报表），受控绑定 `activeScene`。
- 事件订阅：`selectConversation` 时调用 `ensureListener`；组件卸载不依赖手动清理（store 模块级持有 unlisten，会话删除时清理）。

### pages/settings.tsx 扩展：LLM 模型配置卡片

- 加载：`getLlmConfig` 填充表单（model / baseUrl / apiKey / contextWindow / temperature）。
- 保存：`saveLlmConfig`；model 必填前端先校验，错误复用 store 的 error 提示模式。
- 组件：shadcn 既有 input/button/label 组合；api_key 输入框 password 型（不明文回显布局要求：可显示但以掩码样式呈现）。
- 文案注明：api_key 仅存本地 SQLite，不上传。

---

## 调用关系

```
pages/chat.tsx / pages/settings.tsx          ← 组件只碰 store 与组件库
        │
stores/chat.ts ── ensureListener / sendMessage / cancelRun
        │
lib/agent.ts（IPC 归口）─┬─ invoke: agent_send / agent_cancel / llm_config_get / llm_config_save
                        └─ listen: agent://event/{conversationId} ──▶ handleAgentEvent
types/agent.ts ── 上述全部类型镜像（camelCase 与 serde 对齐）
```

---

## 设计要点

1. **运行态并入 chat store 而非独立 store**：流式文本、工具状态本质是"当前会话消息的未落库前缀"，与 messages/conversations 同域——拆两个 store 会出现同一会话两处状态副本（用户明确反对多套状态副本）；`runs` 以 conversationId 键控，与既有 messages 结构对称。
2. **loopFinished 后重拉而非前端拼装落库消息**：assistant/tool/summary 消息是旁路落库的服务端事实，前端拼装容易与 store 层 seq / tool_calls JSON 形状漂移；重拉 listMessages 一次换取渲染数据与服务端严格一致（会话消息量级全量拉取成本可接受，与 selectConversation 同路径）。
3. **监听懒挂载 + 模块级持有**：每会话一个 listen 通道（后端按会话隔离主题），首次选中挂载、删除会话清理；不做全局单监听再分发——按主题订阅让 Tauri 侧路由事件，前端零过滤逻辑。
4. **tool 状态行是 UI 增强而非必需要素**：args 不渲染（可能含大 JSON），只展示 name + outputSummary（后端已截断 200 字符）——避免前端再处理长文本，与后端 summarize 职责分工。
5. **场景即标签页、非会话属性**：scene 存前端 state（activeScene），发送时随 agent_send 携带（用户决策 3）；切换场景不改动会话列表，UI 上是输入区模式切换，与"三场景 = 同一循环不同装配"的模型一致。
6. **IPC 归口红线自检**：`invoke` / `@tauri-apps/api` 只出现在 lib/agent.ts；组件与 store 全部经 lib 函数——domain-extra-rule §3 的静态检测项直接覆盖。

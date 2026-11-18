# 步骤 07：前端接线——types 镜像、lib 封装与 chat store 替换 mock

> 文件：`src/types/chat.ts`（新建）、`src/lib/chat.ts`（新建）、`src/stores/chat.ts`（改造）、`src/pages/chat.tsx`（微调）
> 依赖：[步骤 06](./06-app-commands.md)

---

## 目标

前端从 mock 切换到真实 IPC：`types/chat.ts` 镜像 Rust DTO，`lib/chat.ts` 归口封装（IPC 红线），`chat store` 对外 action 签名保持不变、内部全部改为 IPC 调用，组件层尽量不感知。

---

## 模块结构

```
src/
├── types/chat.ts        ← 新建：Rust DTO 镜像（camelCase 字段一一对应）
├── lib/chat.ts          ← 新建：会话域 IPC 封装
├── stores/chat.ts       ← 改造：删 mock，action 异步化
└── pages/chat.tsx       ← 微调：适配异步 action
```

---

## 核心定义

### types/chat.ts

```ts
/** 项目：对应一个本地 workspace 文件夹（镜像 shared::dto::chat::ProjectDto） */
export interface ProjectDto {
  id: string;
  name: string;
  /** workspace 文件夹绝对路径 */
  path: string;
  createdAt: string;   // RFC3339
  updatedAt: string;
}

export interface ConversationDto {
  id: string;
  projectId: string;
  title: string;
  model: string;
  status: "active" | "archived";
  createdAt: string;
  updatedAt: string;
}

export interface MessageDto {
  id: string;
  conversationId: string;
  seq: number;
  /** system | user | assistant | tool | summary */
  role: "system" | "user" | "assistant" | "tool" | "summary";
  content: string;
  toolCalls: unknown[] | null;
  toolCallId: string | null;
  status: "complete" | "truncated";
  compactedUptoSeq: number | null;
  createdAt: string;
}
```

### lib/chat.ts（IPC 归口红线：全前端只有本文件 invoke）

```ts
import { invoke } from "@tauri-apps/api/core";
import type { ProjectDto, ConversationDto, MessageDto } from "@/types/chat";

/** lib 层统一错误包装：AppError{code,message} → 带语义的 Error，不让原始错误裸抛 UI */
async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> { /* ... */ }

export function listProjects(): Promise<ProjectDto[]> { /* invoke("project_list") */ }
export function createProject(input: { path: string; name?: string }): Promise<ProjectDto> { /* ... */ }
export function updateProject(input: { id: string; name: string }): Promise<ProjectDto> { /* ... */ }
export function deleteProject(id: string): Promise<void> { /* ... */ }

export function listConversations(projectId: string): Promise<ConversationDto[]> { /* ... */ }
export function createConversation(input: { projectId: string; title?: string }): Promise<ConversationDto> { /* ... */ }
export function deleteConversation(id: string): Promise<void> { /* ... */ }

export function listMessages(input: { conversationId: string; beforeSeq?: number; limit?: number }): Promise<MessageDto[]> { /* ... */ }
export function appendMessage(input: { conversationId: string; content: string }): Promise<MessageDto> { /* ... */ }
```

### stores/chat.ts 改造要点（对外签名不变）

```ts
interface ChatState {
  projects: ChatProject[];          // 改为直接持有 ProjectDto（或映射后的展示类型）
  conversations: ChatConversation[];
  messages: Record<string, ChatMessage[]>;
  activeConversationId: string | null;
  loading: boolean;                 // 新增：首次拉取/loading 态，供 UI 骨架
  selectConversation: (conversationId: string) => void;   // 内部触发 listMessages 拉取
  addProject: (project: { name: string; path: string }) => Promise<void>;   // async 化
  addConversation: (projectId: string) => void;   // 内部 createConversation → 列表插入 + 选中
  removeProject: (projectId: string) => void;     // 内部 deleteProject → 本地同步清理
  removeConversation: (conversationId: string) => void;
  sendMessage: (text: string) => void;            // appendMessage 落用户消息；assistant 仍为前端占位（ADR-008 前保持现状）
}
```

- 入口初始化：`chat.tsx`（或 store 创建后）调用一次 `listProjects` + 逐项目 `listConversations` 填充树。
- mock 数据块（`MOCK_*`、`nextId`）整体删除。
- 失败处理：IPC 失败经 store 捕获后置入新增的 `error: string | null` 状态，UI 侧已有能力展示则复用，无则仅 `console.error` + 保持空态（lib 层已包装语义错误，不裸抛）。

### pages/chat.tsx 微调

- `addProject` 变为 `Promise<void>`：调用处 `void addProject(...)` 或随调用处既有交互调整（选择文件夹 → `createProject` 失败弹错误提示）。
- 其余组件（树、消息流、输入框）依赖的 action 签名不变，原则上零改动。

---

## 调用关系

```
pages/chat.tsx ──▶ stores/chat.ts（zustand）──▶ lib/chat.ts（invoke 归口）──▶ app command（步骤 06）
     │                     │
     │                     └─ types/chat.ts 类型镜像（camelCase 与 Rust serde 对齐）
     └─ components（树/消息流/输入框）：只依赖 store action，不感知 IPC
```

---

## 设计要点

1. **IPC 红线归口**：`invoke` 只出现在 `lib/chat.ts`（红线 §3 静态检测对象），stores / components 一律经 lib 函数。
2. **组件层零感知原则**：现有树/消息组件依赖的 action 名称与参数尽量不变，mock → IPC 的改造收敛在 store 内部，避免牵连 UI 回归。
3. **乐观更新 + 服务端返回校正**：`addConversation` / `sendMessage` 先用本地临时对象即时渲染，IPC 返回后以服务端 DTO（真实 id / seq / createdAt）替换——保持现有"发送即上屏"的体验；`removeProject` / `removeConversation` 先本地移除再异步删除（端侧单用户，冲突面可忽略）。
4. **不引入轮询/订阅**：消息列表只在选中会话与发送动作时拉取；`agent://event/{id}` 事件流订阅属 ADR-008（loop）范围，本计划不做。
5. **ChatMessage 展示类型收敛**：store 内部 `ChatMessage` 可继续只保留渲染所需字段（role / content / createdAt），由 `MessageDto` 投影而来——前端类型镜像要全（types 层），展示投影要瘦（store 层）。

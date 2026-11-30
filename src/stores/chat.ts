/**
 * chat store：对话域前端状态。
 * 数据来自后端 IPC（经 lib/chat 与 lib/agent 归口）：project ↔ 本地文件夹，conversation 隶属 project。
 * 写操作采用乐观更新 + 服务端返回校正；IPC 失败写入 error 状态供 UI 展示，不裸抛到组件层。
 * 运行态（流式缓冲 / 工具状态 / running）与对话态合并管理：runs 以 conversationId 键控，
 * 避免同一会话两处状态副本（ADR-008 事件流渲染）。
 */
import { create } from "zustand";

import {
  cancelAgent,
  listenAgentEvents,
  sendAgentMessage,
} from "@/lib/agent";
import {
  createConversation,
  createProject,
  deleteConversation,
  deleteProject,
  listConversations,
  listMessages,
  listProjects,
} from "@/lib/chat";
import type { AgentEvent, Scene, ToolCallInfo } from "@/types/agent";
import type { ConversationDto, MessageDto, ProjectDto } from "@/types/chat";

export type MessageRole = "user" | "assistant" | "tool";

/** 项目：对应一个本地文件夹（由 ProjectDto 投影的展示类型） */
export interface ChatProject {
  id: string;
  /** 展示名（默认取文件夹名） */
  name: string;
  /** 本地文件夹路径 */
  path: string;
}

export interface ChatConversation {
  id: string;
  projectId: string;
  title: string;
  updatedAt: string;
}

export interface ChatMessage {
  id: string;
  conversationId: string;
  role: MessageRole;
  content: string;
  createdAt: string;
  /** role=assistant：本轮思维链正文（m0004 落库回读，历史渲染用） */
  reasoning?: string;
  /** role=assistant：模型发起的工具调用（落库 toolCalls JSON 投影） */
  toolCalls?: ToolCallInfo[];
  /** role=tool：对应的调用 id（观察结果归属用） */
  toolCallId?: string;
}

/** 运行态工具调用行（running=调用中；完成后带 200 字符摘要） */
export interface RunToolCall {
  call: ToolCallInfo;
  running: boolean;
  summary?: string;
}

/** 产物预览目标（抽屉渲染与内容拉取的唯一依据；workspaceRoot 在 openArtifact 时一次性解析固化） */
export interface ArtifactPreviewTarget {
  /** 产物纯文件名（.fac/outputs/ 下） */
  filename: string;
  /** 产物类型（report / dashboard / chart / data） */
  kind: string;
  /** 项目本地文件夹绝对路径（点击时由 activeConversation 解析，不随会话切换漂移） */
  workspaceRoot: string;
}

/** 运行态的一轮：assistant 文本 + reasoning + 该轮发起的工具调用（与历史轮次渲染同构） */
export interface RunTurn {
  /** 本轮正文（增量追加） */
  text: string;
  /** 本轮思维链（增量追加；轮次边界随 assistant 消息落库 m0004，历史可回放） */
  reasoning: string;
  /** 本轮工具调用行 */
  toolCalls: RunToolCall[];
}

/** 单会话循环运行态（ADR-008 事件流渲染；按轮次拆分，与历史渲染统一） */
export interface AgentRunState {
  running: boolean;
  /** 轮次列表：tokenDelta/reasoningDelta 追加到最后一轮；toolCallStarted 归属当前轮；
      工具调用已出现的轮"封口"（后续正文开新轮），与历史按 seq 分轮一致 */
  turns: RunTurn[];
}

/** 空运行态 */
const emptyRun = (): AgentRunState => ({ running: false, turns: [] });

/** 统一的时间展示格式：yyyy-MM-dd HH:mm */
const fmt = (d: Date) =>
  `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")} ` +
  `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;

const fmtDate = (iso: string) => fmt(new Date(iso));

/** 乐观更新用的临时对象 id（前缀 tmp- 标识，IPC 返回后以服务端记录替换） */
const tempId = (prefix: string) => `${prefix}-tmp-${Math.random().toString(36).slice(2)}`;

// ---- DTO → 展示投影（types 层镜像要全，store 层投影要瘦） ----

const toProject = (dto: ProjectDto): ChatProject => ({ id: dto.id, name: dto.name, path: dto.path });

const toConversation = (dto: ConversationDto): ChatConversation => ({
  id: dto.id,
  projectId: dto.projectId,
  title: dto.title,
  updatedAt: fmtDate(dto.updatedAt),
});

/** 消息投影：user / assistant（含 toolCalls）保留，tool 观察保留（归属渲染用），
    system / summary 不上屏 */
const toMessage = (dto: MessageDto): ChatMessage | null => {
  if (dto.role === "user" || dto.role === "assistant") {
    return {
      id: dto.id,
      conversationId: dto.conversationId,
      role: dto.role,
      content: dto.content,
      createdAt: fmtDate(dto.createdAt),
      reasoning: dto.reasoning ?? undefined,
      toolCalls: (dto.toolCalls as ToolCallInfo[] | null) ?? undefined,
    };
  }
  if (dto.role === "tool" && dto.toolCallId) {
    return {
      id: dto.id,
      conversationId: dto.conversationId,
      role: "tool",
      content: dto.content,
      createdAt: fmtDate(dto.createdAt),
      toolCallId: dto.toolCallId,
    };
  }
  return null;
};

/** 历史轮次：与 RunTurn 同构的渲染单元（assistant reasoning + 正文 + 其工具调用 + 观察全文） */
export interface HistoryTurn {
  id: string;
  role: "user" | "assistant";
  content: string;
  createdAt: string;
  /** 本轮思维链（落库回读；无则为 undefined） */
  reasoning?: string;
  toolCalls: { call: ToolCallInfo; running?: false; output?: string }[];
}

/** 消息列表 → 轮次视图：user 独立成轮；assistant 成轮并携带 reasoning / toolCalls；
    tool 观察按 toolCallId 回填到最近可匹配的 assistant 轮 */
export function buildHistoryTurns(messages: ChatMessage[]): HistoryTurn[] {
  const turns: HistoryTurn[] = [];
  for (const m of messages) {
    if (m.role === "user") {
      turns.push({ id: m.id, role: "user", content: m.content, createdAt: m.createdAt, toolCalls: [] });
    } else if (m.role === "assistant") {
      turns.push({
        id: m.id,
        role: "assistant",
        content: m.content,
        createdAt: m.createdAt,
        reasoning: m.reasoning,
        toolCalls: (m.toolCalls ?? []).map((call) => ({ call })),
      });
    } else if (m.role === "tool") {
      for (let i = turns.length - 1; i >= 0; i--) {
        const t = turns[i];
        if (t.role !== "assistant") continue;
        const slot = t.toolCalls.find((tc) => tc.call.id === m.toolCallId) ?? t.toolCalls.find((tc) => !tc.output);
        if (slot) {
          slot.output = m.content;
          break;
        }
      }
    }
  }
  return turns;
}

interface ChatState {
  projects: ChatProject[];
  conversations: ChatConversation[];
  /** 按 conversationId 归组的消息列表 */
  messages: Record<string, ChatMessage[]>;
  activeConversationId: string | null;
  /** 首次拉取进行中（供 UI 区分"加载中"与"无项目"） */
  loading: boolean;
  /** 最近一次 IPC 失败的语义化错误信息（组件层可展示/清除） */
  error: string | null;
  /** 应用启动时初始化：拉取项目树 + 逐项目会话列表填充树 */
  bootstrap: () => Promise<void>;
  /** 清除错误提示 */
  clearError: () => void;
  /** 选中会话（同时触发消息列表拉取） */
  selectConversation: (conversationId: string) => void;
  /** 新建项目（对应一个本地文件夹），返回新项目 id */
  addProject: (project: { name: string; path: string }) => Promise<string>;
  /** 在指定项目下新建会话并选中它，返回服务端会话 id（乐观插入后替换） */
  addConversation: (projectId: string) => Promise<string>;
  /** 移除项目：连带移除其下所有会话与消息；若选中会话被移除则清空选中态 */
  removeProject: (projectId: string) => void;
  /** 删除会话及其全部消息；若是当前选中则清空选中态 */
  removeConversation: (conversationId: string) => void;
  /** 发送消息：乐观插入用户消息 → agent_send 启动循环（过程经事件流回传）；modelId 为选中的模型，缺省用默认模型 */
  sendMessage: (text: string, modelId?: string | null) => void;
  /** 当前输入区场景（三态切换：问数/看板/报表；scene 随 agent_send 携带，非会话属性） */
  activeScene: Scene;
  /** 切换场景 */
  setScene: (scene: Scene) => void;
  /** conversationId → 单会话循环运行态 */
  runs: Record<string, AgentRunState>;
  /** 事件监听懒挂载：会话首次选中时订阅该会话事件流（unlisten 存模块级 Map） */
  ensureListener: (conversationId: string) => void;
  /** 事件处理：tokenDelta 追加缓冲 / toolCallStarted·Finished 更新列表 / loopFinished 收尾 */
  handleAgentEvent: (ev: AgentEvent) => void;
  /** 取消当前会话循环 */
  cancelRun: (conversationId: string) => void;
  /** 产物预览目标（null = 抽屉关闭；openArtifact 解析失败时写 error 并保持关闭） */
  artifactPreview: ArtifactPreviewTarget | null;
  /** 打开产物预览抽屉（filename/kind 来自工具调用 args；workspaceRoot 由当前选中会话解析） */
  openArtifact: (target: { filename: string; kind: string }) => void;
  /** 关闭产物预览抽屉 */
  closeArtifact: () => void;
}

/** 会话事件流 unlisten 句柄（模块级持有：懒挂载 + 会话删除清理，组件卸载不清） */
const unlisteners = new Map<string, () => void>();

/** 流式增量追加到运行态轮次（content / reasoning 同一套轮次封口规则） */
const appendDelta = (cid: string, kind: "content" | "reasoning", delta: string) => {
  useChatStore.setState((s) => {
    const run = s.runs[cid] ?? emptyRun();
    const turns = [...run.turns];
    const last = turns[turns.length - 1];
    // 最后一轮已携带工具调用 = 该轮已封口：后续输出开新轮（与历史按 seq 分轮一致）
    if (!last || last.toolCalls.length > 0) {
      turns.push({
        text: kind === "content" ? delta : "",
        reasoning: kind === "reasoning" ? delta : "",
        toolCalls: [],
      });
    } else if (kind === "content") {
      turns[turns.length - 1] = { ...last, text: last.text + delta };
    } else {
      turns[turns.length - 1] = { ...last, reasoning: last.reasoning + delta };
    }
    return { runs: { ...s.runs, [cid]: { running: true, turns } } };
  });
};

/** 高频 delta 合帧缓冲：模型流式增量可能远高于渲染帧率，逐 token setState 会导致整页重渲染风暴；
    按 ~60ms 一帧合并提交。content / reasoning 分桶累计，帧内顺序不敏感（二者都落在同一轮） */
const pendingDeltas = new Map<string, { content: string; reasoning: string }>();
const deltaTimers = new Map<string, ReturnType<typeof setTimeout>>();
const FLUSH_MS = 60;

/** 立即冲刷该会话的 delta 缓冲（非流式事件前必须同步调用，保证轮次边界顺序正确） */
const flushDeltas = (cid: string) => {
  const timer = deltaTimers.get(cid);
  if (timer) {
    clearTimeout(timer);
    deltaTimers.delete(cid);
  }
  const buf = pendingDeltas.get(cid);
  if (!buf) return;
  pendingDeltas.delete(cid);
  if (buf.content) appendDelta(cid, "content", buf.content);
  if (buf.reasoning) appendDelta(cid, "reasoning", buf.reasoning);
};

/** 入队一条 delta（首条启动合帧定时器） */
const queueDelta = (cid: string, kind: "content" | "reasoning", delta: string) => {
  const buf = pendingDeltas.get(cid) ?? { content: "", reasoning: "" };
  buf[kind] += delta;
  pendingDeltas.set(cid, buf);
  if (deltaTimers.has(cid)) return;
  deltaTimers.set(
    cid,
    setTimeout(() => {
      deltaTimers.delete(cid);
      flushDeltas(cid);
    }, FLUSH_MS),
  );
};

/** 清空会话的 delta 缓冲与会帧定时器（删除会话 / 开启新一轮时调用） */
const clearDeltaBuffers = (cid: string) => {
  const timer = deltaTimers.get(cid);
  if (timer) clearTimeout(timer);
  deltaTimers.delete(cid);
  pendingDeltas.delete(cid);
};

export const useChatStore = create<ChatState>()((set, get) => ({
  projects: [],
  conversations: [],
  messages: {},
  activeConversationId: null,
  loading: false,
  error: null,
  activeScene: "ask",
  runs: {},
  artifactPreview: null,

  bootstrap: async () => {
    // 防重入：拉取中或已有数据时跳过（StrictMode 双调用也安全）
    if (get().loading || get().projects.length > 0) return;
    set({ loading: true, error: null });
    try {
      const projects = await listProjects();
      const convLists = await Promise.all(projects.map((p) => listConversations(p.id)));
      set({
        projects: projects.map(toProject),
        conversations: convLists.flatMap((l) => l.map(toConversation)),
        loading: false,
      });
    } catch (err) {
      console.error("会话树初始化失败", err);
      set({ loading: false, error: err instanceof Error ? err.message : String(err) });
    }
  },

  clearError: () => set({ error: null }),

  selectConversation: (conversationId) => {
    set({ activeConversationId: conversationId });
    // 事件监听懒挂载：会话首次选中时订阅（模块级持有，不随组件卸载清理）
    get().ensureListener(conversationId);
    void listMessages({ conversationId })
      .then((dtos) =>
        set((s) => ({
          messages: { ...s.messages, [conversationId]: dtos.map(toMessage).filter((m) => m !== null) },
        })),
      )
      .catch((err) => {
        console.error("拉取消息失败", err);
        set({ error: err instanceof Error ? err.message : String(err) });
      });
  },

  addProject: async ({ name, path }) => {
    try {
      const dto = await createProject({ name, path });
      set((s) => ({ projects: [...s.projects, toProject(dto)] }));
      return dto.id;
    } catch (err) {
      console.error("创建项目失败", err);
      set({ error: err instanceof Error ? err.message : String(err) });
      throw err;
    }
  },

  addConversation: async (projectId) => {
    // 乐观插入临时会话保持"发送即上屏"，IPC 返回后以服务端记录替换
    const temp: ChatConversation = { id: tempId("c"), projectId, title: "新对话", updatedAt: fmt(new Date()) };
    set((s) => ({ conversations: [...s.conversations, temp], activeConversationId: temp.id }));
    try {
      const dto = await createConversation({ projectId });
      // 新会话立即挂事件监听（保证发送前订阅就绪，时序兜底见 sendMessage）
      get().ensureListener(dto.id);
      set((s) => ({
        conversations: s.conversations.map((c) => (c.id === temp.id ? toConversation(dto) : c)),
        activeConversationId: s.activeConversationId === temp.id ? dto.id : s.activeConversationId,
      }));
      return dto.id;
    } catch (err) {
      console.error("创建会话失败", err);
      set((s) => ({
        error: err instanceof Error ? err.message : String(err),
        conversations: s.conversations.filter((c) => c.id !== temp.id),
        activeConversationId: s.activeConversationId === temp.id ? null : s.activeConversationId,
      }));
      throw err;
    }
  },

  removeProject: (projectId) => {
    // 乐观移除：端侧单用户，删除冲突面可忽略；其下会话的监听与运行态一并清理
    set((s) => {
      const removedConvIds = new Set(
        s.conversations.filter((c) => c.projectId === projectId).map((c) => c.id),
      );
      for (const id of removedConvIds) {
        unlisteners.get(id)?.();
        unlisteners.delete(id);
        clearDeltaBuffers(id);
      }
      const messages = { ...s.messages };
      const runs = { ...s.runs };
      for (const id of removedConvIds) {
        delete messages[id];
        delete runs[id];
      }
      return {
        projects: s.projects.filter((p) => p.id !== projectId),
        conversations: s.conversations.filter((c) => !removedConvIds.has(c.id)),
        messages,
        runs,
        activeConversationId:
          s.activeConversationId && removedConvIds.has(s.activeConversationId)
            ? null
            : s.activeConversationId,
      };
    });
    void deleteProject(projectId).catch((err) => {
      console.error("删除项目失败", err);
      set({ error: err instanceof Error ? err.message : String(err) });
    });
  },

  removeConversation: (conversationId) => {
    // 会话删除：清理事件监听与运行态（模块级 unlisten 句柄防泄漏）
    unlisteners.get(conversationId)?.();
    unlisteners.delete(conversationId);
    clearDeltaBuffers(conversationId);
    set((s) => {
      const messages = { ...s.messages };
      delete messages[conversationId];
      const runs = { ...s.runs };
      delete runs[conversationId];
      return {
        conversations: s.conversations.filter((c) => c.id !== conversationId),
        messages,
        runs,
        activeConversationId:
          s.activeConversationId === conversationId ? null : s.activeConversationId,
      };
    });
    void deleteConversation(conversationId).catch((err) => {
      console.error("删除会话失败", err);
      set({ error: err instanceof Error ? err.message : String(err) });
    });
  },

  sendMessage: (text, modelId) => {
    const conversationId = get().activeConversationId;
    if (!conversationId) return;
    // 发送前确保事件监听已挂载：新建会话走 addConversation → sendMessage，
    // 不经 selectConversation，监听必须在此兜底（否则事件流全部丢失、页面假死）
    get().ensureListener(conversationId);
    clearDeltaBuffers(conversationId);
    const now = fmt(new Date());
    const userMsg: ChatMessage = { id: tempId("m"), conversationId, role: "user", content: text, createdAt: now };
    set((s) => ({
      messages: { ...s.messages, [conversationId]: [...(s.messages[conversationId] ?? []), userMsg] },
      conversations: s.conversations.map((c) =>
        c.id === conversationId ? { ...c, updatedAt: now } : c,
      ),
      // 进入运行态：流式缓冲与工具状态清零
      runs: { ...s.runs, [conversationId]: { ...emptyRun(), running: true } },
    }));
    // 循环过程与结果全部经事件流传达；发送失败写 error 状态并复位运行态
    void sendAgentMessage({ conversationId, text, scene: get().activeScene, modelId })
      .then((out) => {
        const real = toMessage(out.userMessage);
        if (!real) return;
        set((s) => ({
          messages: {
            ...s.messages,
            [conversationId]: (s.messages[conversationId] ?? []).map((m) => (m.id === userMsg.id ? real : m)),
          },
        }));
      })
      .catch((err) => {
        console.error("发送消息失败", err);
        set((s) => ({
          error: err instanceof Error ? err.message : String(err),
          runs: { ...s.runs, [conversationId]: { ...emptyRun() } },
        }));
      });
  },

  setScene: (scene) => set({ activeScene: scene }),

  ensureListener: (conversationId) => {
    if (unlisteners.has(conversationId)) return;
    // 先同步占位防抖：订阅 promise 送达前的重复调用不会重复发起
    unlisteners.set(conversationId, () => {});
    void listenAgentEvents(conversationId, (ev) => get().handleAgentEvent(ev))
      .then((unlisten) => {
        unlisteners.set(conversationId, unlisten);
      })
      .catch((err) => {
        // 订阅失败回滚占位，下次选中可重试
        unlisteners.delete(conversationId);
        console.error("挂载事件监听失败", err);
        set({ error: err instanceof Error ? err.message : String(err) });
      });
  },

  handleAgentEvent: (ev) => {
    const cid = ev.conversationId;
    // 非流式事件先同步冲刷 delta 缓冲，保证轮次封口边界顺序正确
    if (ev.type !== "tokenDelta" && ev.type !== "reasoningDelta") {
      flushDeltas(cid);
    }
    // 流式增量走合帧缓冲（~60ms 一帧），不逐 token 触发整页重渲染
    if (ev.type === "tokenDelta" || ev.type === "reasoningDelta") {
      queueDelta(cid, ev.type === "tokenDelta" ? "content" : "reasoning", ev.delta);
      return;
    }
    set((s) => {
      const run = s.runs[cid] ?? emptyRun();
      switch (ev.type) {
        // 工具调用归属当前轮（产生它的 assistant 输出所在轮）
        case "toolCallStarted": {
          const turns = [...run.turns];
          const last = turns[turns.length - 1];
          if (last) {
            turns[turns.length - 1] = { ...last, toolCalls: [...last.toolCalls, { call: ev.call, running: true }] };
          } else {
            turns.push({ text: "", reasoning: "", toolCalls: [{ call: ev.call, running: true }] });
          }
          return { runs: { ...s.runs, [cid]: { running: true, turns } } };
        }
        case "toolCallFinished": {
          // 从后往前匹配该调用（工具在当前轮内完成）
          const turns = [...run.turns];
          for (let i = turns.length - 1; i >= 0; i--) {
            const t = turns[i];
            const idx = t.toolCalls.findIndex((tc) => tc.call.id === ev.callId && tc.running);
            if (idx >= 0) {
              const toolCalls = [...t.toolCalls];
              toolCalls[idx] = { ...toolCalls[idx], running: false, summary: ev.outputSummary };
              turns[i] = { ...t, toolCalls };
              break;
            }
          }
          return { runs: { ...s.runs, [cid]: { running: true, turns } } };
        }
        case "loopFinished": {
          // 收尾：answer → 以服务端为准重拉消息列表（落库消息含 tool / tool_calls 形态，
          // 前端拼装易与 seq / tool_calls JSON 形状漂移）；cancelled → 保留轮次标记中断；
          // error/stuck → error 提示 message 并清空轮次。
          if (ev.reason === "answer") {
            void listMessages({ conversationId: cid })
              .then((dtos) =>
                set((st) => ({
                  messages: {
                    ...st.messages,
                    [cid]: dtos.map(toMessage).filter((m) => m !== null),
                  },
                })),
              )
              .catch((err) => {
                console.error("重拉消息失败", err);
                set({ error: err instanceof Error ? err.message : String(err) });
              });
          } else if (ev.reason === "error" || ev.reason === "stuck") {
            set({ error: ev.message || "智能体任务异常终止" });
          }
          return {
            runs: { ...s.runs, [cid]: { ...emptyRun(), turns: ev.reason === "cancelled" ? run.turns : [] } },
          };
        }
        // loopStarted / loopStep：运行态由 sendMessage 与流式事件维护，无需额外状态
        // conversationRenamed：首轮结束自动命名完成，刷新侧边栏会话标题
        case "conversationRenamed":
          return {
            conversations: s.conversations.map((c) => (c.id === cid ? { ...c, title: ev.title } : c)),
          };
        default:
          return {};
      }
    });
  },

  cancelRun: (conversationId) => {
    void cancelAgent(conversationId).catch((err) => {
      console.error("取消失败", err);
      set({ error: err instanceof Error ? err.message : String(err) });
    });
  },

  openArtifact: ({ filename, kind }) => {
    // 解析当前选中会话所属项目的本地文件夹路径（点击时固化，后续会话切换不影响已开抽屉）
    const cid = get().activeConversationId;
    const conv = cid ? get().conversations.find((c) => c.id === cid) : null;
    const project = conv ? get().projects.find((p) => p.id === conv.projectId) : null;
    if (!project?.path) {
      set({ error: "无法定位产物所在项目（当前会话缺少项目路径）" });
      return;
    }
    set({ artifactPreview: { filename, kind, workspaceRoot: project.path } });
  },

  closeArtifact: () => set({ artifactPreview: null }),
}));

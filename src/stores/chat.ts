/**
 * chat store：对话域前端状态。
 * 数据来自后端 IPC（经 lib/chat 归口）：project ↔ 本地文件夹，conversation 隶属 project。
 * 写操作采用乐观更新 + 服务端返回校正；IPC 失败写入 error 状态供 UI 展示，不裸抛到组件层。
 */
import { create } from "zustand";

import {
  appendMessage,
  createConversation,
  createProject,
  deleteConversation,
  deleteProject,
  listConversations,
  listMessages,
  listProjects,
} from "@/lib/chat";
import type { ConversationDto, MessageDto, ProjectDto } from "@/types/chat";

export type MessageRole = "user" | "assistant";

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
}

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

/** 仅保留可渲染的消息角色（tool / summary 的展示形态由 ADR-008/009 定义） */
const toMessage = (dto: MessageDto): ChatMessage | null =>
  dto.role === "user" || dto.role === "assistant"
    ? { id: dto.id, conversationId: dto.conversationId, role: dto.role, content: dto.content, createdAt: fmtDate(dto.createdAt) }
    : null;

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
  /** 发送消息：立即落一条用户消息，并追加一条占位助手回复（后续替换为智能体流式输出） */
  sendMessage: (text: string) => void;
}

export const useChatStore = create<ChatState>()((set, get) => ({
  projects: [],
  conversations: [],
  messages: {},
  activeConversationId: null,
  loading: false,
  error: null,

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
    // 乐观移除：端侧单用户，删除冲突面可忽略
    set((s) => {
      const removedConvIds = new Set(
        s.conversations.filter((c) => c.projectId === projectId).map((c) => c.id),
      );
      const messages = { ...s.messages };
      for (const id of removedConvIds) delete messages[id];
      return {
        projects: s.projects.filter((p) => p.id !== projectId),
        conversations: s.conversations.filter((c) => !removedConvIds.has(c.id)),
        messages,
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
    set((s) => {
      const messages = { ...s.messages };
      delete messages[conversationId];
      return {
        conversations: s.conversations.filter((c) => c.id !== conversationId),
        messages,
        activeConversationId:
          s.activeConversationId === conversationId ? null : s.activeConversationId,
      };
    });
    void deleteConversation(conversationId).catch((err) => {
      console.error("删除会话失败", err);
      set({ error: err instanceof Error ? err.message : String(err) });
    });
  },

  sendMessage: (text) => {
    const conversationId = get().activeConversationId;
    if (!conversationId) return;
    const now = fmt(new Date());
    const userMsg: ChatMessage = { id: tempId("m"), conversationId, role: "user", content: text, createdAt: now };
    // 占位回复：智能体接入后改为流式返回（ADR-008）
    const reply: ChatMessage = {
      id: tempId("m"),
      conversationId,
      role: "assistant",
      content: "（占位）已收到你的问题，智能体分析链路接入后这里会返回描述性统计分析结果。",
      createdAt: now,
    };
    set((s) => ({
      messages: { ...s.messages, [conversationId]: [...(s.messages[conversationId] ?? []), userMsg, reply] },
      conversations: s.conversations.map((c) =>
        c.id === conversationId ? { ...c, updatedAt: now } : c,
      ),
    }));
    void appendMessage({ conversationId, content: text })
      .then((dto) => {
        const real = toMessage(dto);
        if (!real) return;
        set((s) => ({
          messages: {
            ...s.messages,
            [conversationId]: (s.messages[conversationId] ?? []).map((m) => (m.id === userMsg.id ? real : m)),
          },
        }));
      })
      .catch((err) => {
        console.error("消息落库失败", err);
        set({ error: err instanceof Error ? err.message : String(err) });
      });
  },
}));

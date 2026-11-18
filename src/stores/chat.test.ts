/**
 * chat store 测试：mock 掉 lib/chat（IPC 归口层），验证乐观更新与服务端校正行为。
 */
import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("@/lib/chat", () => ({
  listProjects: vi.fn(),
  createProject: vi.fn(),
  updateProject: vi.fn(),
  deleteProject: vi.fn(),
  listConversations: vi.fn(),
  createConversation: vi.fn(),
  deleteConversation: vi.fn(),
  listMessages: vi.fn(),
  appendMessage: vi.fn(),
}));

import {
  appendMessage,
  createConversation,
  createProject,
  deleteProject,
  listConversations,
  listMessages,
  listProjects,
} from "@/lib/chat";
import type { ConversationDto, MessageDto } from "@/types/chat";
import { useChatStore } from "@/stores/chat";

/** 只重置数据字段（zustand setState 为浅合并，不覆盖真实 action 实现） */
const resetStore = () =>
  useChatStore.setState({
    projects: [],
    conversations: [],
    messages: {},
    activeConversationId: null,
    loading: false,
    error: null,
  });

const projectDto = (id: string, path: string) => ({
  id,
  name: `name-${id}`,
  path,
  createdAt: "2026-11-18T10:00:00Z",
  updatedAt: "2026-11-18T10:00:00Z",
});

const conversationDto = (id: string, projectId: string): ConversationDto => ({
  id,
  projectId,
  title: "新对话",
  model: "deepseek:deepseek-chat",
  status: "active",
  createdAt: "2026-11-18T10:00:00Z",
  updatedAt: "2026-11-18T10:05:00Z",
});

const messageDto = (id: string, conversationId: string, seq: number): MessageDto => ({
  id,
  conversationId,
  seq,
  role: "user",
  content: `msg-${seq}`,
  toolCalls: null,
  toolCallId: null,
  status: "complete",
  compactedUptoSeq: null,
  createdAt: "2026-11-18T10:06:00Z",
});

beforeEach(() => {
  resetStore();
  vi.clearAllMocks();
});

describe("chat store", () => {
  it("bootstrap 拉取项目树与会话列表", async () => {
    vi.mocked(listProjects).mockResolvedValue([projectDto("p1", "/tmp/a")]);
    vi.mocked(listConversations).mockResolvedValue([conversationDto("c1", "p1")]);

    await useChatStore.getState().bootstrap();

    expect(useChatStore.getState().projects).toHaveLength(1);
    expect(useChatStore.getState().projects[0].name).toBe("name-p1");
    expect(useChatStore.getState().conversations).toHaveLength(1);
    expect(useChatStore.getState().loading).toBe(false);
  });

  it("addProject 返回服务端 id 并入列表", async () => {
    vi.mocked(createProject).mockResolvedValue(projectDto("p1", "/tmp/a"));

    const id = await useChatStore.getState().addProject({ name: "name-p1", path: "/tmp/a" });

    expect(id).toBe("p1");
    expect(useChatStore.getState().projects[0].id).toBe("p1");
  });

  it("addConversation 乐观插入后以服务端记录替换临时会话", async () => {
    vi.mocked(createConversation).mockResolvedValue(conversationDto("c-real", "p1"));

    const promise = useChatStore.getState().addConversation("p1");
    // 乐观阶段：临时会话立即上屏并被选中
    expect(useChatStore.getState().activeConversationId).toContain("tmp");

    const id = await promise;
    expect(id).toBe("c-real");
    const state = useChatStore.getState();
    expect(state.activeConversationId).toBe("c-real");
    expect(state.conversations[0].id).toBe("c-real");
  });

  it("addConversation 失败时移除临时会话并记录 error", async () => {
    vi.mocked(createConversation).mockRejectedValue(new Error("boom"));

    await expect(useChatStore.getState().addConversation("p1")).rejects.toThrow("boom");

    const state = useChatStore.getState();
    expect(state.conversations).toHaveLength(0);
    expect(state.activeConversationId).toBeNull();
    expect(state.error).toBe("boom");
  });

  it("sendMessage 乐观上屏并替换为服务端消息", async () => {
    vi.mocked(appendMessage).mockResolvedValue(messageDto("m-real", "c1", 1));
    useChatStore.setState({ activeConversationId: "c1" });

    useChatStore.getState().sendMessage("你好");

    // 乐观阶段：用户消息 + 占位回复
    let list = useChatStore.getState().messages["c1"];
    expect(list).toHaveLength(2);
    expect(list[0].role).toBe("user");

    await vi.waitFor(() => {
      const updated = useChatStore.getState().messages["c1"];
      expect(updated.some((m) => m.id === "m-real")).toBe(true);
    });
    list = useChatStore.getState().messages["c1"];
    expect(list[0].id).toBe("m-real");
    expect(list[0].createdAt).not.toContain("Z");
  });

  it("removeProject 乐观移除并级联清空选中态与消息", () => {
    vi.mocked(deleteProject).mockResolvedValue(undefined);
    useChatStore.setState({
      projects: [{ id: "p1", name: "n", path: "/tmp/a" }],
      conversations: [{ id: "c1", projectId: "p1", title: "t", updatedAt: "x" }],
      messages: { c1: [{ id: "m1", conversationId: "c1", role: "user", content: "x", createdAt: "x" }] },
      activeConversationId: "c1",
    });

    useChatStore.getState().removeProject("p1");

    const state = useChatStore.getState();
    expect(state.projects).toHaveLength(0);
    expect(state.conversations).toHaveLength(0);
    expect(state.messages.c1).toBeUndefined();
    expect(state.activeConversationId).toBeNull();
  });

  it("selectConversation 拉取消息并过滤不可渲染角色", async () => {
    vi.mocked(listMessages).mockResolvedValue([
      messageDto("m1", "c1", 1),
      { ...messageDto("m2", "c1", 2), role: "tool" },
    ]);

    useChatStore.getState().selectConversation("c1");

    await vi.waitFor(() => {
      expect(useChatStore.getState().messages.c1).toHaveLength(1);
    });
    expect(useChatStore.getState().messages.c1[0].id).toBe("m1");
    expect(useChatStore.getState().activeConversationId).toBe("c1");
  });
});

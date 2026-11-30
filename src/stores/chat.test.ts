/**
 * chat store 测试：mock 掉 lib/chat 与 lib/agent（IPC 归口层），
 * 验证乐观更新、服务端校正与 ADR-008 事件流运行态处理。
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

vi.mock("@/lib/agent", () => ({
  sendAgentMessage: vi.fn(),
  cancelAgent: vi.fn(),
  listenAgentEvents: vi.fn(),
  listProviders: vi.fn(),
  saveProvider: vi.fn(),
  listModels: vi.fn(),
  setDefaultModel: vi.fn(),
  listLlmModels: vi.fn(),
}));

import {
  createConversation,
  createProject,
  deleteProject,
  listConversations,
  listMessages,
  listProjects,
} from "@/lib/chat";
import { listenAgentEvents, sendAgentMessage } from "@/lib/agent";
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
    activeScene: "ask",
    runs: {},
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
  reasoning: null,
  status: "complete",
  compactedUptoSeq: null,
  createdAt: "2026-11-18T10:06:00Z",
});

beforeEach(() => {
  resetStore();
  vi.clearAllMocks();
  // addConversation / sendMessage 现在会自动挂事件监听，统一给 mock 一个可 await 的返回
  vi.mocked(listenAgentEvents).mockResolvedValue(() => {});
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

  it("sendMessage 乐观上屏用户消息并启动循环（占位回复已移除）", async () => {
    vi.mocked(sendAgentMessage).mockResolvedValue({
      conversationId: "c1",
      userMessage: messageDto("m-real", "c1", 1),
    });
    useChatStore.setState({ activeConversationId: "c1" });

    useChatStore.getState().sendMessage("你好");

    // 乐观阶段：仅用户消息上屏；运行态进入 running（ADR-008：过程经事件流回传）
    let list = useChatStore.getState().messages["c1"];
    expect(list).toHaveLength(1);
    expect(list[0].role).toBe("user");
    expect(useChatStore.getState().runs.c1?.running).toBe(true);
    expect(sendAgentMessage).toHaveBeenCalledWith(
      expect.objectContaining({ conversationId: "c1", text: "你好", scene: "ask" }),
    );

    await vi.waitFor(() => {
      const updated = useChatStore.getState().messages["c1"];
      expect(updated.some((m) => m.id === "m-real")).toBe(true);
    });
    list = useChatStore.getState().messages["c1"];
    expect(list[0].id).toBe("m-real");
    expect(list[0].createdAt).not.toContain("Z");
  });

  it("sendMessage 失败时记录 error 并复位运行态", async () => {
    vi.mocked(sendAgentMessage).mockRejectedValue(new Error("[agent_busy] 智能体任务进行中"));
    useChatStore.setState({ activeConversationId: "c1" });

    useChatStore.getState().sendMessage("你好");

    await vi.waitFor(() => {
      expect(useChatStore.getState().error).toContain("agent_busy");
    });
    expect(useChatStore.getState().runs.c1?.running).toBe(false);
  });

  it("handleAgentEvent 流式按轮次拆分：正文累计 → 工具封口 → 新轮开新气泡", async () => {
    useChatStore.setState({ activeConversationId: "c1" });
    const handle = useChatStore.getState().handleAgentEvent;

    handle({ type: "tokenDelta", conversationId: "c1", delta: "结论" });
    handle({ type: "tokenDelta", conversationId: "c1", delta: "是 300" });
    handle({
      type: "toolCallStarted",
      conversationId: "c1",
      call: { id: "call_1", name: "preview_data", args: {} },
    });
    handle({ type: "toolCallFinished", conversationId: "c1", callId: "call_1", outputSummary: "前 5 行" });
    // 工具完成后新正文 → 封口旧轮，开启新轮
    handle({ type: "tokenDelta", conversationId: "c1", delta: "补充说明" });

    // 流式增量经 60ms 合帧缓冲后提交
    await vi.waitFor(() => {
      const run = useChatStore.getState().runs.c1;
      expect(run?.running).toBe(true);
      expect(run?.turns).toHaveLength(2);
      expect(run?.turns[0].text).toBe("结论是 300");
      expect(run?.turns[0].toolCalls).toEqual([
        { call: { id: "call_1", name: "preview_data", args: {} }, running: false, summary: "前 5 行" },
      ]);
      expect(run?.turns[1].text).toBe("补充说明");
      expect(run?.turns[1].toolCalls).toHaveLength(0);
    });
  });

  it("handleAgentEvent reasoningDelta 归属当前轮且不与正文混串", async () => {
    useChatStore.setState({ activeConversationId: "c1" });
    const handle = useChatStore.getState().handleAgentEvent;

    handle({ type: "reasoningDelta", conversationId: "c1", delta: "先想" });
    handle({ type: "tokenDelta", conversationId: "c1", delta: "正文" });
    handle({ type: "reasoningDelta", conversationId: "c1", delta: "再想" });

    await vi.waitFor(() => {
      const run = useChatStore.getState().runs.c1;
      expect(run?.turns).toHaveLength(1);
      expect(run?.turns[0].reasoning).toBe("先想再想");
      expect(run?.turns[0].text).toBe("正文");
    });
  });

  it("handleAgentEvent loopFinished(answer) 重拉消息并复位运行态", async () => {
    useChatStore.setState({
      activeConversationId: "c1",
      runs: { c1: { running: true, turns: [{ text: "部分", reasoning: "", toolCalls: [] }] } },
    });
    vi.mocked(listMessages).mockResolvedValue([
      messageDto("m1", "c1", 1),
      { ...messageDto("m2", "c1", 2), role: "assistant", content: "最终答案" },
    ]);

    useChatStore
      .getState()
      .handleAgentEvent({ type: "loopFinished", conversationId: "c1", reason: "answer", message: "" });

    await vi.waitFor(() => {
      expect(useChatStore.getState().messages.c1).toHaveLength(2);
    });
    const run = useChatStore.getState().runs.c1;
    expect(run?.running).toBe(false);
    expect(run?.turns).toHaveLength(0);
  });

  it("handleAgentEvent loopFinished(cancelled) 保留轮次", () => {
    useChatStore.setState({
      activeConversationId: "c1",
      runs: { c1: { running: true, turns: [{ text: "已生成一半", reasoning: "", toolCalls: [] }] } },
    });

    useChatStore
      .getState()
      .handleAgentEvent({ type: "loopFinished", conversationId: "c1", reason: "cancelled", message: "已取消" });

    const run = useChatStore.getState().runs.c1;
    expect(run?.running).toBe(false);
    expect(run?.turns[0].text).toBe("已生成一半"); // 取消时已聚合轮次保留
  });

  it("handleAgentEvent loopFinished(stuck/error) 写入 error", () => {
    useChatStore.setState({ activeConversationId: "c1", error: null });

    useChatStore
      .getState()
      .handleAgentEvent({ type: "loopFinished", conversationId: "c1", reason: "stuck", message: "兜底终止" });

    expect(useChatStore.getState().error).toBe("兜底终止");
  });

  it("handleAgentEvent conversationRenamed 更新对应会话标题", () => {
    useChatStore.setState({
      conversations: [
        { id: "c1", projectId: "p1", title: "新对话", updatedAt: "x" },
        { id: "c2", projectId: "p1", title: "新对话", updatedAt: "x" },
      ],
    });

    useChatStore.getState().handleAgentEvent({ type: "conversationRenamed", conversationId: "c1", title: "销售数据分析" });

    const conversations = useChatStore.getState().conversations;
    expect(conversations.find((c) => c.id === "c1")?.title).toBe("销售数据分析");
    expect(conversations.find((c) => c.id === "c2")?.title).toBe("新对话");
  });

  it("ensureListener 会话首次选中时挂载事件监听", () => {
    // 用独立会话 id：unlisteners 为模块级 Map，跨测试不清理，重复 id 会命中占位跳过
    vi.mocked(listenAgentEvents).mockResolvedValue(() => {});

    useChatStore.getState().ensureListener("c-listen");
    expect(listenAgentEvents).toHaveBeenCalledWith("c-listen", expect.any(Function));
    useChatStore.getState().ensureListener("c-listen");
    expect(listenAgentEvents).toHaveBeenCalledTimes(1);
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

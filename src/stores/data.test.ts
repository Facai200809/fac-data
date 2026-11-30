/**
 * data store 测试：mock 掉 lib/data（IPC 归口层）与 chat store 的 IPC 依赖，
 * 验证数据源树加载投影、单项目失败聚合、选中态与单项目刷新。
 */
import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("@/lib/data", () => ({
  facOpen: vi.fn(),
  facListTables: vi.fn(),
  facListDatasources: vi.fn(),
  facPreviewTable: vi.fn(),
  facDropTable: vi.fn(),
  facImportFile: vi.fn(),
  facAddConnection: vi.fn(),
  facListConnections: vi.fn(),
  facRemoveConnection: vi.fn(),
}));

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

import { facListDatasources, facOpen } from "@/lib/data";
import { listProjects } from "@/lib/chat";
import { selectDatasourceItems, useDataStore } from "@/stores/data";
import { useChatStore } from "@/stores/chat";
import type { DataSourceDto } from "@/types/data";

const resetStores = () => {
  useDataStore.setState({ datasourcesByProject: {}, activeDatasourceId: null, loading: false, error: null });
  useChatStore.setState({ projects: [], conversations: [], messages: {}, activeConversationId: null, loading: false, error: null, activeScene: "ask", runs: {} });
};

const project = (id: string, path: string) => ({ id, name: `name-${id}`, path });

const datasource = (id: string, name: string, rowCount: number | null = 10): DataSourceDto => ({
  id,
  name,
  alias: null,
  source: `origin/${name}.csv`,
  namespace: "origin",
  table: name,
  rowCount,
  updatedAt: "2026-11-24T10:00:00Z",
});

beforeEach(() => {
  resetStores();
  vi.clearAllMocks();
});

describe("selectDatasourceItems", () => {
  it("按项目顺序投影，展示名 alias ?? name，workspace 取项目路径", () => {
    const items = selectDatasourceItems(
      [project("p1", "/a"), project("p2", "/b")],
      {
        p1: [{ ...datasource("d1", "sales"), alias: "销售" }],
        p2: [datasource("d2", "cost", null)],
      },
    );
    expect(items.map((i) => i.id)).toEqual(["d1", "d2"]);
    expect(items[0].displayName).toBe("销售");
    expect(items[1].displayName).toBe("cost");
    expect(items[0].workspace).toBe("/a");
    expect(items[1].rowCount).toBeNull();
  });

  it("无登记条目的项目投影为空且不报错", () => {
    expect(selectDatasourceItems([project("p1", "/a")], {})).toEqual([]);
  });
});

describe("loadTree", () => {
  it("逐项目 facOpen + facListDatasources 并加载投影", async () => {
    useChatStore.setState({ projects: [project("p1", "/a"), project("p2", "/b")] });
    vi.mocked(facOpen).mockResolvedValue({ tables: 1, connections: 0 });
    vi.mocked(facListDatasources).mockImplementation((ws: string) =>
      Promise.resolve(ws === "/a" ? [datasource("d1", "sales")] : [datasource("d2", "cost", 5)]),
    );

    await useDataStore.getState().loadTree();

    expect(facOpen).toHaveBeenCalledWith("/a");
    expect(useDataStore.getState().error).toBeNull();
    expect(useDataStore.getState().datasourcesByProject["p1"]).toHaveLength(1);
    expect(useDataStore.getState().datasourcesByProject["p2"]?.[0]?.name).toBe("cost");
  });

  it("单项目失败不阻断其他项目，错误聚合进 error", async () => {
    useChatStore.setState({ projects: [project("p1", "/a"), project("p2", "/b")] });
    vi.mocked(facOpen).mockRejectedValueOnce(new Error("[IO] .fac 打开失败"));
    vi.mocked(facOpen).mockResolvedValueOnce({ tables: 0, connections: 0 });
    vi.mocked(facListDatasources).mockResolvedValue([datasource("d2", "cost", 5)]);

    await useDataStore.getState().loadTree();

    expect(useDataStore.getState().error).toContain(".fac 打开失败");
    expect(useDataStore.getState().datasourcesByProject["p1"]).toBeUndefined();
    expect(useDataStore.getState().datasourcesByProject["p2"]).toHaveLength(1);
  });

  it("无项目时直接返回不发起 IPC", async () => {
    // chat bootstrap 正常触达（projects 为空时 loadTree 会先拉项目树），静默返回空列表
    vi.mocked(listProjects).mockResolvedValue([]);
    await useDataStore.getState().loadTree();
    expect(facOpen).not.toHaveBeenCalled();
  });
});

describe("refreshProject / setActive", () => {
  it("refreshProject 仅刷新目标项目且保留其他项目", async () => {
    useDataStore.setState({
      datasourcesByProject: { p1: [datasource("d1", "sales")], p2: [datasource("d2", "cost", 5)] },
    });
    vi.mocked(facListDatasources).mockResolvedValue([datasource("d1", "sales", 99)]);

    await useDataStore.getState().refreshProject({ projectId: "p1", workspace: "/a" });

    const state = useDataStore.getState();
    expect(state.datasourcesByProject["p1"]?.[0]?.rowCount).toBe(99);
    expect(state.datasourcesByProject["p2"]?.[0]?.name).toBe("cost");
  });

  it("refreshProject 失败写入 error 不抛出", async () => {
    vi.mocked(facListDatasources).mockRejectedValue(new Error("boom"));
    await useDataStore.getState().refreshProject({ projectId: "p1", workspace: "/a" });
    expect(useDataStore.getState().error).toContain("boom");
  });

  it("setActive 更新与清除选中态", () => {
    useDataStore.getState().setActive("d1");
    expect(useDataStore.getState().activeDatasourceId).toBe("d1");
    useDataStore.getState().setActive(null);
    expect(useDataStore.getState().activeDatasourceId).toBeNull();
  });
});

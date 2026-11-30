/**
 * data store：数据源域前端状态（数据源树 + 选中态）。
 * 数据源清单来自各项目 manifest 登记表（IPC 经 lib/data 归口）；
 * 选中态供 aside 树与数据源预览页共享，避免两处状态副本。
 * IPC 失败写入 error 供 UI 展示，不裸抛到组件层。
 */
import { create } from "zustand";

import { facListDatasources, facOpen } from "@/lib/data";
import type { DataSourceDto } from "@/types/data";
import { type ChatProject, useChatStore } from "@/stores/chat";

/** 树/预览页共用条目（登记条目 + 所属项目上下文） */
export interface DataSourceItem {
  id: string;
  projectId: string;
  /** 项目本地文件夹路径（预览 / 删表 IPC 的 workspace 参数） */
  workspace: string;
  /** 展示名（alias ?? name） */
  displayName: string;
  namespace: DataSourceDto["namespace"];
  table: string;
  rowCount: number | null;
}

/** 登记条目 → 树/预览共用条目投影（导出供纯函数测试） */
export function selectDatasourceItems(
  projects: ChatProject[],
  datasourcesByProject: Record<string, DataSourceDto[]>,
): DataSourceItem[] {
  return projects.flatMap((p) =>
    (datasourcesByProject[p.id] ?? []).map((d) => ({
      id: d.id,
      projectId: p.id,
      workspace: p.path,
      displayName: d.alias ?? d.name,
      namespace: d.namespace,
      table: d.table,
      rowCount: d.rowCount,
    })),
  );
}

interface DataState {
  /** projectId → 数据源登记条目 */
  datasourcesByProject: Record<string, DataSourceDto[]>;
  /** 当前选中的数据源条目 id（null = 未选中） */
  activeDatasourceId: string | null;
  loading: boolean;
  error: string | null;
  /** 全量加载：chat 项目树（空则先 bootstrap）→ 逐项目 facOpen + facListDatasources（并行；单项目失败不阻断，聚合进 error） */
  loadTree: () => Promise<void>;
  /** 单项目刷新（导入 / 删表后联动侧边栏树） */
  refreshProject: (target: { projectId: string; workspace: string }) => Promise<void>;
  setActive: (id: string | null) => void;
}

export const useDataStore = create<DataState>()((set) => ({
  datasourcesByProject: {},
  activeDatasourceId: null,
  loading: false,
  error: null,

  loadTree: async () => {
    const chat = useChatStore.getState();
    if (chat.projects.length === 0 && !chat.loading) {
      await chat.bootstrap();
    }
    const projects = useChatStore.getState().projects;
    if (projects.length === 0) {
      set({ loading: false });
      return;
    }
    set({ loading: true, error: null });
    const results = await Promise.allSettled(
      projects.map(async (p) => {
        await facOpen(p.path);
        return { projectId: p.id, datasources: await facListDatasources(p.path) } as const;
      }),
    );
    const datasourcesByProject: Record<string, DataSourceDto[]> = {};
    const errors: string[] = [];
    for (const r of results) {
      if (r.status === "fulfilled") {
        datasourcesByProject[r.value.projectId] = r.value.datasources;
      } else {
        errors.push(r.reason instanceof Error ? r.reason.message : String(r.reason));
      }
    }
    set({ datasourcesByProject, loading: false, error: errors.length ? errors.join("；") : null });
  },

  refreshProject: async ({ projectId, workspace }) => {
    try {
      const datasources = await facListDatasources(workspace);
      set((s) => ({ datasourcesByProject: { ...s.datasourcesByProject, [projectId]: datasources } }));
    } catch (err) {
      set({ error: err instanceof Error ? err.message : String(err) });
    }
  },

  setActive: (id) => set({ activeDatasourceId: id }),
}));

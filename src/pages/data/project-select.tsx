/**
 * 数据页公共件：项目（workspace）选择器。
 * 数据域页面都围绕一个项目 workspace 工作（.fac 归属项目目录），
 * 当前会话域没有全局"当前项目"概念，故各数据页顶部以选择器显式圈定，
 * 取值来自 chat store 的项目树（不发额外 IPC）。
 */
import { useEffect, useState } from "react";

import { facOpen } from "@/lib/data";
import { useChatStore } from "@/stores/chat";

interface FacProjectState {
  /** 当前选中的项目 id（无项目时为 null） */
  projectId: string | null;
  /** 当前选中的 workspace 路径（无项目时为 null） */
  workspace: string | null;
  projectName: string | null;
  options: { path: string; name: string }[];
  /** 切换选中项目（按 options 下标） */
  select: (index: number) => void;
}

/** 当前数据页项目选择状态（页面局部状态，不进全局 store——导入是一次性动作） */
export function useFacProject(): FacProjectState {
  const projects = useChatStore((s) => s.projects);
  const [index, setIndex] = useState(0);
  const options = projects.map((p) => ({ path: p.path, name: p.name }));
  const current = options[Math.min(index, Math.max(options.length - 1, 0))] ?? null;
  const project = current ? projects.find((p) => p.path === current.path) ?? null : null;
  return {
    projectId: project?.id ?? null,
    workspace: current?.path ?? null,
    projectName: current?.name ?? null,
    options,
    select: setIndex,
  };
}

/** 项目选择器 + fac_open 幂等就绪（workspace 变化即触发；就绪失败在旁展示错误） */
export function ProjectSelect({
  workspace,
  options,
  onSelect,
  onWorkspaceChange,
}: {
  workspace: string | null;
  options: { path: string; name: string }[];
  onSelect: (index: number) => void;
  /** fac_open 完成（成功或失败）后回调，payload 为错误信息或 null */
  onWorkspaceChange?: (error: string | null) => void;
}) {
  const [readyError, setReadyError] = useState<string | null>(null);
  useEffect(() => {
    if (!workspace) return;
    let cancelled = false;
    facOpen(workspace)
      .then(() => {
        if (!cancelled) setReadyError(null);
        onWorkspaceChange?.(null);
      })
      .catch((err) => {
        const message = err instanceof Error ? err.message : String(err);
        if (!cancelled) setReadyError(message);
        onWorkspaceChange?.(message);
      });
    return () => {
      cancelled = true;
    };
    // onWorkspaceChange 由调用方以稳定引用传入，不参与触发
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [workspace]);

  if (options.length === 0) {
    return <p className="text-sm text-muted-foreground">尚无项目，请先在工作台创建项目（对应本地文件夹）。</p>;
  }
  return (
    <div className="flex items-center gap-3">
      <select
        aria-label="选择项目"
        className="h-8 rounded-lg border border-border bg-background px-2 text-sm outline-none focus-visible:border-ring"
        value={Math.max(options.findIndex((o) => o.path === workspace), 0)}
        onChange={(e) => onSelect(Number(e.target.value))}
      >
        {options.map((o, i) => (
          <option key={o.path} value={i}>
            {o.name}
          </option>
        ))}
      </select>
      {readyError && <span className="text-xs text-destructive">{readyError}</span>}
    </div>
  );
}

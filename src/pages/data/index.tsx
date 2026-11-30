/**
 * 数据源页：侧边栏选中的数据源预览（前 N 行只读快照）+ 删表。
 * 选中态来自 data store（与 aside 树共享），无选中时展示 upload-cloud 插画空态；
 * 导入对话框空态入口保留（侧边栏项目行尾"添加数据源"全程可用）。
 */
import { useCallback, useEffect, useMemo, useState } from "react";

import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { ConnectionDialog } from "@/components/data/connection-dialog";
import { ImportDialog } from "@/components/data/import-dialog";
import { UploadCloud } from "@/components/upload-cloud";
import { facDropTable, facPreviewTable } from "@/lib/data";
import { type DataSourceItem, selectDatasourceItems, useDataStore } from "@/stores/data";
import { useChatStore } from "@/stores/chat";

/** 预览行数（首屏快速预览档位） */
const PREVIEW_ROWS = 50;

/** namespace 展示名（badge 文案） */
const NAMESPACE_LABELS: Record<string, string> = {
  origin: "origin 导入",
  derived: "derived 派生",
  metrics: "metrics 指标",
};

export default function DataSourcesPage() {
  const projects = useChatStore((s) => s.projects);
  const datasourcesByProject = useDataStore((s) => s.datasourcesByProject);
  const activeId = useDataStore((s) => s.activeDatasourceId);
  const setActive = useDataStore((s) => s.setActive);
  const refreshProject = useDataStore((s) => s.refreshProject);
  /** 导入对话框开关（空态"导入文件"按钮入口） */
  const [importOpen, setImportOpen] = useState(false);
  /** 连接数据库对话框开关（空态"连接数据库"按钮入口） */
  const [connOpen, setConnOpen] = useState(false);
  const [preview, setPreview] = useState<{ columns: string[]; rows: Record<string, unknown>[] } | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  /** 删表确认目标（null = 关闭确认框） */
  const [dropTarget, setDropTarget] = useState<DataSourceItem | null>(null);

  const items = useMemo(
    () => selectDatasourceItems(projects, datasourcesByProject),
    [projects, datasourcesByProject],
  );
  const active = useMemo(() => items.find((i) => i.id === activeId) ?? null, [items, activeId]);

  // 选中变化 → 拉取预览快照（切换取消旧请求，避免竞态覆盖）
  useEffect(() => {
    if (!active) {
      setPreview(null);
      return;
    }
    let cancelled = false;
    setBusy(true);
    setError(null);
    facPreviewTable(active.workspace, active.table, active.namespace, PREVIEW_ROWS)
      .then((result) => {
        if (cancelled) return;
        setPreview({ columns: result.columns.map((c) => c.name), rows: result.rows });
      })
      .catch((err) => {
        if (cancelled) return;
        setError(err instanceof Error ? err.message : String(err));
        setPreview(null);
      })
      .finally(() => {
        if (!cancelled) setBusy(false);
      });
    return () => {
      cancelled = true;
    };
  }, [active]);

  /** 确认删表：物理 DROP + manifest 同步（origin 文件保留可重导入） */
  const confirmDrop = useCallback(async () => {
    if (!dropTarget) return;
    setBusy(true);
    setError(null);
    try {
      await facDropTable(dropTarget.workspace, dropTarget.table, dropTarget.namespace);
      const target = dropTarget;
      setDropTarget(null);
      if (activeId === target.id) {
        setActive(null);
      }
      await refreshProject({ projectId: target.projectId, workspace: target.workspace });
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
      setDropTarget(null);
    } finally {
      setBusy(false);
    }
  }, [dropTarget, activeId, setActive, refreshProject]);

  return (
    <div className="flex h-full flex-col gap-4 p-6">
      {error && (
        <p className="rounded-lg border border-destructive/40 bg-destructive/10 px-3 py-2 text-sm text-destructive">
          {error}
        </p>
      )}

      {active ? (
        <section className="flex min-h-0 flex-1 flex-col gap-2 rounded-lg border border-border p-3">
          <div className="flex items-center justify-between">
            <h2 className="flex items-center gap-2 text-sm font-medium">
              <span className="rounded bg-muted px-1.5 py-0.5 text-xs text-muted-foreground">
                {NAMESPACE_LABELS[active.namespace] ?? active.namespace}
              </span>
              {active.displayName} 预览（前 {PREVIEW_ROWS} 行）
            </h2>
            <Button variant="destructive" size="sm" disabled={busy} onClick={() => setDropTarget(active)}>
              删除数据源
            </Button>
          </div>
          <div className="min-h-0 flex-1 overflow-auto">
            {preview && preview.rows.length > 0 ? (
              <table className="w-full border-collapse text-sm">
                <thead>
                  <tr>
                    {preview.columns.map((c) => (
                      <th
                        key={c}
                        className="sticky top-0 border-b border-border bg-background px-2 py-1.5 text-left font-medium whitespace-nowrap"
                      >
                        {c}
                      </th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {preview.rows.map((row, i) => (
                    <tr key={i} className="odd:bg-muted/40">
                      {preview.columns.map((c) => (
                        <td key={c} className="max-w-64 truncate border-b border-border/50 px-2 py-1.5">
                          {row[c] === null || row[c] === undefined ? "—" : String(row[c])}
                        </td>
                      ))}
                    </tr>
                  ))}
                </tbody>
              </table>
            ) : (
              <p className="text-sm text-muted-foreground">{busy ? "加载中…" : "该表没有数据行。"}</p>
            )}
          </div>
        </section>
      ) : (
        <section className="flex min-h-0 flex-1 flex-col items-center justify-center gap-4 overflow-y-auto">
          <UploadCloud
            title="尚无数据源"
            description="从左侧选择数据源查看预览，或导入 Excel、CSV、JSON 文件、连接外部数据库创建第一个数据源。"
            hue="teal"
          />
          <div className="flex items-center gap-3">
            <Button size="sm" variant="outline" onClick={() => setConnOpen(true)}>
              连接数据库
            </Button>
            <Button size="sm" onClick={() => setImportOpen(true)}>
              导入文件
            </Button>
          </div>
        </section>
      )}

      <ImportDialog open={importOpen} onOpenChange={setImportOpen} />

      <ConnectionDialog open={connOpen} onOpenChange={setConnOpen} />

      <AlertDialog open={dropTarget !== null} onOpenChange={(open) => !open && setDropTarget(null)}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>删除数据源 {dropTarget?.displayName}？</AlertDialogTitle>
            <AlertDialogDescription>
              将从数据库物理删除对应表 {dropTarget?.namespace}.{dropTarget?.table}
              并同步登记；导入源文件保留，可重新导入恢复。此操作不可撤销。
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>取消</AlertDialogCancel>
            <AlertDialogAction onClick={() => void confirmDrop()}>删除</AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </div>
  );
}

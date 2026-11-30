/**
 * ImportDialog：新建数据源对话框表单（选文件 → 项目/sheet/命名 → IPC 导入 → 刷新树）。
 * 取代旧 /data/import 独立页面；新建语义（表已存在报错，更新走树条目按钮）；
 * 数据源登记命名（name/alias）随导入写入 manifest 登记表，导入成功后联动
 * data store（单项目刷新 + 选中新数据源）并关闭对话框。
 * projectPath 可预圈定目标项目（侧边栏项目行尾"添加数据源"入口传入）。
 */
import { useEffect, useState } from "react";

import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { pickDataFile } from "@/lib/dialog";
import { facImportFile } from "@/lib/data";
import { ProjectSelect, useFacProject } from "@/pages/data/project-select";
import { useDataStore } from "@/stores/data";

export function ImportDialog({
  open,
  onOpenChange,
  projectPath,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** 预圈定目标项目（workspace 路径；null/缺省 = 取项目列表默认第一项） */
  projectPath?: string | null;
}) {
  const { projectId, workspace, options, select } = useFacProject();
  const refreshProject = useDataStore((s) => s.refreshProject);
  const setActive = useDataStore((s) => s.setActive);

  // 预圈定项目：对话框打开时按传入 workspace 路径切到对应项目
  useEffect(() => {
    if (!open || !projectPath) return;
    const index = options.findIndex((o) => o.path === projectPath);
    if (index >= 0) select(index);
    // options 随项目列表重建，select 为 setState 稳定引用
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, projectPath]);

  /** 选定的数据文件绝对路径（null = 未选） */
  const [path, setPath] = useState<string | null>(null);
  /** xlsx/xls 工作表名（空 = 第一个可见 sheet） */
  const [sheet, setSheet] = useState("");
  /** 数据源名称（缺省随所选文件 stem 自动填充，可改） */
  const [name, setName] = useState("");
  /** 显示别名（可空） */
  const [alias, setAlias] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const reset = () => {
    setPath(null);
    setSheet("");
    setName("");
    setAlias("");
    setError(null);
  };

  const handlePickFile = async () => {
    const selected = await pickDataFile();
    if (!selected) return;
    setPath(selected);
    // 名称缺省 = 文件原名 stem（用户可改）
    const stem = selected.split("/").pop()?.replace(/\.[^.]+$/, "") ?? "";
    setName(stem);
  };

  const handleImport = async () => {
    if (!workspace || !path) return;
    setBusy(true);
    setError(null);
    try {
      const report = await facImportFile(workspace, path, {
        sheet: sheet || undefined,
        name: name || undefined,
        alias: alias || undefined,
      });
      // 导入成功：联动侧边栏树并选中新数据源，关闭对话框（预览页即时呈现）
      if (projectId) {
        await refreshProject({ projectId, workspace });
      }
      setActive(report.datasourceId);
      reset();
      onOpenChange(false);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>新建数据源</DialogTitle>
          <DialogDescription>
            导入 Excel（xlsx/xls）、CSV、JSON 文件为项目数据表并登记为数据源；workspace 内文件原地引用，外部文件复制进
            .fac/origin 留血缘副本。更新已有数据源请使用侧边栏条目的更新按钮。
          </DialogDescription>
        </DialogHeader>

        <div className="flex flex-col gap-3 py-1">
          {options.length > 1 && (
            <label className="flex flex-col gap-1 text-xs text-muted-foreground">
              目标项目
              <ProjectSelect options={options} workspace={workspace} onSelect={select} />
            </label>
          )}

          <div className="flex items-center gap-2">
            <Button variant="outline" size="sm" onClick={() => void handlePickFile()}>
              选择文件
            </Button>
            <span className="min-w-0 flex-1 truncate text-xs text-muted-foreground">
              {path ?? "未选择文件（xlsx/xls/csv/json）"}
            </span>
          </div>

          <label className="flex flex-1 flex-col gap-1 text-xs text-muted-foreground">
            工作表名（xlsx/xls，可空）
            <input
              aria-label="工作表名"
              className="h-8 rounded-lg border border-border bg-background px-2 text-sm text-foreground outline-none focus-visible:border-ring"
              value={sheet}
              onChange={(e) => setSheet(e.target.value)}
              placeholder="默认第一个可见 sheet"
            />
          </label>

          <div className="flex gap-3">
            <label className="flex flex-1 flex-col gap-1 text-xs text-muted-foreground">
              数据源名称
              <input
                aria-label="数据源名称"
                className="h-8 rounded-lg border border-border bg-background px-2 text-sm text-foreground outline-none focus-visible:border-ring"
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="默认取文件名"
              />
            </label>
            <label className="flex flex-1 flex-col gap-1 text-xs text-muted-foreground">
              别名（可空）
              <input
                aria-label="数据源别名"
                className="h-8 rounded-lg border border-border bg-background px-2 text-sm text-foreground outline-none focus-visible:border-ring"
                value={alias}
                onChange={(e) => setAlias(e.target.value)}
                placeholder="展示用别名"
              />
            </label>
          </div>

          {error && (
            <p className="rounded-lg border border-destructive/40 bg-destructive/10 px-3 py-2 text-sm text-destructive">
              {error}
            </p>
          )}
        </div>

        <DialogFooter>
          <Button variant="outline" onClick={() => onOpenChange(false)} disabled={busy}>
            取消
          </Button>
          <Button onClick={() => void handleImport()} disabled={busy || !path || !workspace}>
            {busy ? "导入中…" : "导入"}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

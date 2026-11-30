/**
 * DataSourceTree：aside 数据源模式的树（项目 → 数据源登记条目）。
 * 业务组装层：chat 项目列表 + data store 登记清单 → 通用 TreeSidebar；
 * 挂载时全量加载，选中态写入 data store 供数据源预览页消费。
 * 头部"添加项目"；项目行尾"添加数据源"（预圈定目标项目）；条目行尾
 * 「重新导入 / 删除」（重新导入 = 弹文件选择器，用所选文件 DROP + 重建 + manifest
 * 刷新，登记信息不变；删除 = 二次确认后物理删表并同步登记）。
 */
import {
  FileUpIcon,
  FolderInputIcon,
  Table2Icon,
  Trash2Icon,
  UploadIcon,
} from "lucide-react";
import { toast } from "@yusufceng1z/ding-react";
import { useEffect, useMemo, useState } from "react";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
  AlertDialogTrigger,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { ImportDialog } from "@/components/data/import-dialog";
import { TreeSidebar, type TreeGroup, type TreeItem } from "@/components/tree-sidebar";
import { facDropTable, facUpdateDatasource } from "@/lib/data";
import { pickDataFile, pickFolder } from "@/lib/dialog";
import { type DataSourceItem, selectDatasourceItems, useDataStore } from "@/stores/data";
import { useChatStore } from "@/stores/chat";

export function DataSourceTree({ className }: { className?: string }) {
  const projects = useChatStore((s) => s.projects);
  const addProject = useChatStore((s) => s.addProject);
  const datasourcesByProject = useDataStore((s) => s.datasourcesByProject);
  const activeId = useDataStore((s) => s.activeDatasourceId);
  const setActive = useDataStore((s) => s.setActive);
  const refreshProject = useDataStore((s) => s.refreshProject);
  const loadTree = useDataStore((s) => s.loadTree);
  /** 导入对话框开关（项目行尾"添加数据源"触发） */
  const [importOpen, setImportOpen] = useState(false);
  /** 导入预圈定项目（workspace 路径；null = 对话框自行默认） */
  const [importTargetPath, setImportTargetPath] = useState<string | null>(null);

  // 挂载即全量加载（store 内部幂等；失败聚合在 error，不打断树渲染）
  useEffect(() => {
    void loadTree();
  }, [loadTree]);

  const groups = useMemo<TreeGroup[]>(
    () => projects.map((p) => ({ id: p.id, name: p.name })),
    [projects],
  );
  const fullItems = useMemo(
    () => selectDatasourceItems(projects, datasourcesByProject),
    [projects, datasourcesByProject],
  );
  const items = useMemo<TreeItem[]>(
    () =>
      fullItems.map((i) => ({
        id: i.id,
        groupId: i.projectId,
        name: i.displayName,
        hint: i.rowCount === null ? "已失效" : `${i.rowCount} 行`,
      })),
    [fullItems],
  );

  // 添加项目：系统文件夹选择器 → 以文件夹名作为项目名（失败已由 store 记录展示）
  const handleAddProject = async () => {
    const path = await pickFolder("选择项目文件夹");
    if (!path) return;
    const name = path.split("/").filter(Boolean).pop() ?? path;
    try {
      await addProject({ name, path });
    } catch {
      // 错误已由 store 记录并展示
    }
  };

  /** 针对项目的添加数据源：预圈定目标项目后打开导入对话框 */
  const handleImportTo = (projectId: string) => {
    const project = projects.find((p) => p.id === projectId);
    setImportTargetPath(project?.path ?? null);
    setImportOpen(true);
  };

  /** 重新导入数据源：弹文件选择器 → 用所选文件 DROP + 重建（登记信息不变，取消不打断） */
  const handleUpdate = async (item: DataSourceItem) => {
    const path = await pickDataFile();
    if (!path) return;
    try {
      await facUpdateDatasource(item.workspace, item.id, path);
      await refreshProject({ projectId: item.projectId, workspace: item.workspace });
      toast.success("数据源已更新", { description: `${item.displayName} 已按所选文件重建` });
    } catch (err) {
      toast.error("重新导入失败", { description: err instanceof Error ? err.message : String(err) });
    }
  };

  /** 删除数据源：物理删表 + 登记同步移除（含二次确认） */
  const handleDrop = async (target: DataSourceItem) => {
    try {
      await facDropTable(target.workspace, target.table, target.namespace);
      if (activeId === target.id) {
        setActive(null);
      }
      await refreshProject({ projectId: target.projectId, workspace: target.workspace });
      toast.success("数据源已删除", { description: `${target.displayName} 的表与登记已同步移除` });
    } catch (err) {
      toast.error("删除失败", { description: err instanceof Error ? err.message : String(err) });
    }
  };

  return (
    <>
      <TreeSidebar
        title="数据源"
        groups={groups}
        items={items}
        activeItemId={activeId}
        onSelectItem={(item) => setActive(item.id)}
        itemIcon={Table2Icon}
        headerActions={
          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  aria-label="添加项目"
                  className="relative text-muted-foreground"
                  onClick={() => void handleAddProject()}
                  variant="ghost"
                  size="icon-xs"
                />
              }
            >
              <FolderInputIcon className="size-4" />
            </TooltipTrigger>
            <TooltipContent>添加项目</TooltipContent>
          </Tooltip>
        }
        renderGroupTrailing={(group) => (
          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  aria-label={`在项目「${group.name}」下添加数据源`}
                  className="relative me-1 text-muted-foreground opacity-0 transition-opacity focus-visible:opacity-100 group-hover/row:opacity-100"
                  onClick={(e) => {
                    e.stopPropagation();
                    handleImportTo(group.id);
                  }}
                  variant="ghost"
                  size="icon-xs"
                />
              }
            >
              <UploadIcon className="size-4" />
            </TooltipTrigger>
            <TooltipContent>添加数据源</TooltipContent>
          </Tooltip>
        )}
        renderItemTrailing={(treeItem) => {
          const item = fullItems.find((i) => i.id === treeItem.id);
          if (!item) return null;
          return (
            <>
              <Tooltip>
                <TooltipTrigger
                  render={
                    <Button
                      aria-label={`重新导入数据源「${item.displayName}」`}
                      className="relative me-1 text-muted-foreground opacity-0 transition-opacity focus-visible:opacity-100 group-hover/row:opacity-100"
                      onClick={(e) => {
                        e.stopPropagation();
                        void handleUpdate(item);
                      }}
                      variant="ghost"
                      size="icon-xs"
                    />
                  }
                >
                  <FileUpIcon className="size-4" />
                </TooltipTrigger>
                <TooltipContent>重新选择文件重建此数据源（登记信息不变）</TooltipContent>
              </Tooltip>
              <AlertDialog>
                <AlertDialogTrigger
                  render={
                    <Button
                      aria-label={`删除数据源「${item.displayName}」`}
                      className="relative me-1.5 text-destructive opacity-0 transition-opacity hover:bg-destructive/10 hover:text-destructive focus-visible:opacity-100 group-hover/row:opacity-100"
                      onClick={(e) => e.stopPropagation()}
                      variant="ghost"
                      size="icon-xs"
                    />
                  }
                >
                  <Trash2Icon className="size-4" />
                </AlertDialogTrigger>
                <AlertDialogContent>
                  <AlertDialogHeader>
                    <AlertDialogTitle>删除数据源「{item.displayName}」？</AlertDialogTitle>
                    <AlertDialogDescription>
                      将从数据库物理删除对应表 {item.namespace}.{item.table}
                      并同步登记；导入源文件保留，可重新导入恢复。此操作不可撤销。
                    </AlertDialogDescription>
                  </AlertDialogHeader>
                  <AlertDialogFooter>
                    <AlertDialogCancel>取消</AlertDialogCancel>
                    <AlertDialogAction variant="destructive" onClick={() => void handleDrop(item)}>
                      删除
                    </AlertDialogAction>
                  </AlertDialogFooter>
                </AlertDialogContent>
              </AlertDialog>
            </>
          );
        }}
        className={className}
      />
      <ImportDialog
        open={importOpen}
        onOpenChange={(open) => {
          setImportOpen(open);
          if (!open) setImportTargetPath(null);
        }}
        projectPath={importTargetPath}
      />
    </>
  );
}

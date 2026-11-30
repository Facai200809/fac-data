/**
 * 产物预览抽屉：右侧滑出 Sheet，正文为 ArtifactPreview（jit-viewer 懒加载渲染）。
 * 目标（filename/kind/workspaceRoot）来自 chat store.artifactPreview；打开即拉取内容，不预加载。
 * 头部：filename + 类型徽标 + "系统打开"（tauri opener，经 lib 归口）。
 */
import { toast } from "@yusufceng1z/ding-react";
import { ExternalLinkIcon } from "lucide-react";

import ArtifactPreview from "@/components/artifact-preview";
import { Button } from "@/components/ui/button";
import { Sheet, SheetContent, SheetHeader, SheetTitle } from "@/components/ui/sheet";
import { useArtifactPreview } from "@/hooks/use-artifact-preview";
import { openArtifactExternally } from "@/lib/artifact";
import { useChatStore } from "@/stores/chat";

/** 产物类型 → 中文徽标文案（与后端 VALID_KINDS 对齐） */
const KIND_LABELS: Record<string, string> = {
  report: "报告",
  dashboard: "看板",
  chart: "图表",
  data: "数据",
};

export function ArtifactSheet() {
  const target = useChatStore((s) => s.artifactPreview);
  const closeArtifact = useChatStore((s) => s.closeArtifact);
  const { blob, loading, error } = useArtifactPreview(target);

  const filename = target?.filename ?? "";
  const kindLabel = KIND_LABELS[target?.kind ?? ""] ?? "数据";

  /** 系统打开：workspace outputs 目录下的完整绝对路径交给系统默认应用 */
  const handleOpenExternally = () => {
    if (!target) return;
    const fullPath = `${target.workspaceRoot}/.fac/outputs/${target.filename}`;
    openArtifactExternally(fullPath).catch((err) => {
      console.error("系统打开产物失败", err);
      toast.error("系统打开失败", { description: err instanceof Error ? err.message : String(err) });
    });
  };

  return (
    <Sheet onOpenChange={(open) => !open && closeArtifact()} open={!!target}>
      <SheetContent>
        <SheetHeader className="flex-row items-center gap-2 pr-12">
          <SheetTitle className="min-w-0 flex-1 truncate" title={filename}>
            {filename}
          </SheetTitle>
          <span className="shrink-0 rounded bg-muted px-1.5 py-0.5 text-muted-foreground text-xs">{kindLabel}</span>
          <Button disabled={!target} onClick={handleOpenExternally} size="sm" variant="ghost">
            <ExternalLinkIcon />
            系统打开
          </Button>
        </SheetHeader>
        {/* 正文：jit-viewer 容器需要确定高度（flex-1 + min-h-0），渲染器按容器实测尺寸计算 scale */}
        <div className="min-h-0 flex-1">
          {target && <ArtifactPreview blob={blob} error={error} filename={filename} loading={loading} />}
        </div>
      </SheetContent>
    </Sheet>
  );
}

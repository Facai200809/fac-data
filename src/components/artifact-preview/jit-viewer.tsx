// artifact-preview/jit-viewer.tsx
// jit-viewer 封装（重型：依赖 three/pdfjs/WASM）。独立模块 + default export，
// 供外层 React.lazy 动态导入，避免重库进入主包首屏。状态归口本文件。
// 决策依据：fac-ai-panel ADR-012 同款渲染方案（用户拍板引入 jit-viewer）。
import { useCallback, useEffect, useRef, useState } from "react";
import { DownloadIcon } from "lucide-react";
import { createViewer, detectFileType, type FileType, type ViewerInstance } from "jit-viewer";
import "jit-viewer/style.css";

import { Button } from "@/components/ui/button";
import { useResolvedTheme } from "@/hooks/use-resolved-theme";

interface JitViewerProps {
  blob: Blob;
  filename: string;
}

/**
 * 构造 jit-viewer 工具栏配置：仅保留顶部缩放/旋转/全屏/翻页。
 * 不启用内置「下载」按钮——其 downloadFile 在 link.click() 后【同步】revokeObjectURL，
 * 下载会卡在「未确认 .crdownload」，改由本组件悬浮按钮自实现安全下载。
 */
function buildToolbarConfig(type: FileType) {
  // 各类型默认按钮（video/model3d 有专属项），其余走通用组合
  const defaults: Partial<Record<FileType, string[]>> = {
    video: ["zoom", "fullscreen", "video"],
    model3d: ["fullscreen", "model3d"],
  };
  const items = defaults[type] ?? ["zoom", "rotate", "fullscreen", "pagination"];
  return { items: items.map((t) => ({ type: t })), position: "top" as const };
}

/** 未知类型的纯文本兜底视图（jit-viewer 无法识别时不进 createViewer，直接展示原文） */
const FallbackText = ({ text }: { text: string }) => (
  <pre className="h-full overflow-auto p-4 text-sm [overflow-wrap:anywhere]">{text}</pre>
);

/** 非 unknown 类型产物预览主体：blob 就绪后挂载 Viewer 实例；渲染期错误由组件内部兜底展示（不白屏） */
const JitArtifactViewer = ({ blob, filename }: JitViewerProps) => {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const viewerRef = useRef<ViewerInstance | null>(null);
  const [renderError, setRenderError] = useState<string | null>(null);
  const [fallbackText, setFallbackText] = useState<string | null>(null);
  const theme = useResolvedTheme();

  // 安全下载：替代 jit-viewer 内置 download（其 click 后同步 revokeObjectURL 会卡下载）
  const handleDownload = useCallback(() => {
    const url = URL.createObjectURL(blob);
    const link = document.createElement("a");
    link.href = url;
    link.download = filename || "download";
    link.style.display = "none";
    document.body.appendChild(link);
    link.click();
    // 延迟撤销：Chrome/WKWebView 在下载 finalize/重命名阶段才读取 blob，立即撤销会卡成「未确认」
    setTimeout(() => {
      link.remove();
      URL.revokeObjectURL(url);
    }, 2000);
  }, [blob, filename]);

  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;
    let cancelled = false;
    let viewer: ViewerInstance | null = null;
    setRenderError(null);
    setFallbackText(null);

    const mount = () => {
      if (cancelled) return;
      // jit-viewer 对纯 Blob 仅按 MIME 识别类型，需转为带文件名的 File 才能按扩展名识别
      const file = new File([blob], filename, { type: blob.type || "" });
      // 显式指定文件类型（避免自动识别不稳落到 unknown → 黑屏）
      const type = detectFileType(file, filename);
      // 用容器实测像素尺寸而非 '100%' 字符串：渲染器按「容器宽度 / 内容宽度」算 scale，
      // 收到字符串或 0 宽 → scale=0 → 内容 0px 露出底色
      const rect = el.getBoundingClientRect();
      viewer = createViewer({
        target: el,
        file,
        type,
        filename,
        theme,
        toolbar: buildToolbarConfig(type),
        width: rect.width > 0 ? rect.width : "100%",
        height: rect.height > 0 ? rect.height : 640,
        onError: (err: Error) => {
          if (!cancelled) setRenderError(err?.message || "产物渲染失败");
        },
      });
      viewerRef.current = viewer;
      void viewer.mount();
    };

    // unknown 类型不进渲染器：读全文走纯文本兜底
    if (detectFileType(new File([blob], filename, { type: blob.type || "" }), filename) === "unknown") {
      void blob.text().then((text) => {
        if (!cancelled) setFallbackText(text);
      });
      return () => {
        cancelled = true;
      };
    }
    mount();

    return () => {
      cancelled = true;
      viewer?.destroy();
      viewerRef.current = null;
    };
    // blob/filename/theme 变化即重建实例并复位渲染错误
  }, [blob, filename, theme]);

  return (
    <div className="relative h-full w-full">
      <div ref={containerRef} className="h-full w-full" />
      {fallbackText !== null && <FallbackText text={fallbackText} />}
      {/* 渲染失败：覆盖层保留容器与下载入口，不白屏 */}
      {renderError && (
        <div className="absolute inset-0 flex flex-col items-center justify-center gap-1.5 bg-popover">
          <p className="text-sm font-medium text-destructive">预览失败</p>
          <p className="max-w-[80%] text-center text-muted-foreground [overflow-wrap:anywhere]">{renderError}</p>
        </div>
      )}
      {/* 悬浮安全下载按钮：jit-viewer 内置下载有 revoke bug，自实现规避 */}
      <Button
        size="icon"
        className="absolute right-4 bottom-4 z-10 shadow-lg"
        aria-label="下载文件"
        onClick={handleDownload}
      >
        <DownloadIcon />
      </Button>
    </div>
  );
};

export default JitArtifactViewer;

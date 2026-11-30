/**
 * 产物预览数据 hook：按抽屉目标拉取产物全文并构造 blob。
 * 数据链路对齐参考实现（fac-ai-panel use-artifact-preview）：
 * store.artifactPreview 变化 → readArtifact IPC → Blob{mime} → 注入 ArtifactPreview 容器。
 */
import { useEffect, useState } from "react";

import { mimeByFilename, readArtifact } from "@/lib/artifact";
import type { ArtifactPreviewTarget } from "@/stores/chat";

/** 产物预览数据态（blob=null 表示未就绪；error 非空 = 拉取失败） */
export interface ArtifactPreviewData {
  blob: Blob | null;
  loading: boolean;
  error: string | null;
}

const empty: ArtifactPreviewData = { blob: null, loading: false, error: null };

/** 拉取目标产物的文本内容并包装为带 MIME 的 blob；target 为 null 时回到空态 */
export function useArtifactPreview(target: ArtifactPreviewTarget | null): ArtifactPreviewData {
  const [state, setState] = useState<ArtifactPreviewData>(empty);

  const filename = target?.filename ?? null;
  const workspaceRoot = target?.workspaceRoot ?? null;

  useEffect(() => {
    if (!filename || !workspaceRoot) {
      setState(empty);
      return;
    }
    let cancelled = false;
    setState({ blob: null, loading: true, error: null });
    readArtifact(workspaceRoot, filename)
      .then((text) => {
        if (cancelled) return;
        setState({ blob: new Blob([text], { type: mimeByFilename(filename) }), loading: false, error: null });
      })
      .catch((err) => {
        if (cancelled) return;
        console.error("产物读取失败", err);
        setState({ blob: null, loading: false, error: err instanceof Error ? err.message : String(err) });
      });
    return () => {
      cancelled = true;
    };
  }, [filename, workspaceRoot]);

  return state;
}

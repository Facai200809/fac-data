// 产物预览容器：按需懒加载 jit-viewer 重型渲染器（React.lazy 动态导入，
// 依赖 three/pdfjs/WASM 运行时，不应进入主包首屏）。
// 纯展示组件：数据（blob/filename/loading/error）由 use-artifact-preview 注入，
// 不依赖 stores / lib（与参考实现 f-artifact-preview 同构）。
import { lazy, Suspense } from "react";
import { Loader2Icon } from "lucide-react";

// 懒加载：chunk 在首次打开产物抽屉时才下载，从首屏剥离 three(≈700K) 等重依赖
const JitArtifactViewer = lazy(() => import("./jit-viewer"));

interface ArtifactPreviewProps {
  /** 产物二进制（null = 未就绪） */
  blob: Blob | null;
  /** 展示文件名（含后缀，供 jit-viewer 类型识别） */
  filename: string;
  /** 拉取中 */
  loading: boolean;
  /** 拉取/渲染错误信息（null = 无） */
  error: string | null;
}

const Loader = () => (
  <div className="flex h-full flex-col items-center justify-center gap-2 text-muted-foreground">
    <Loader2Icon className="size-5 animate-spin" />
    <span className="text-sm">加载产物中…</span>
  </div>
);

const ArtifactPreview = ({ blob, filename, loading, error }: ArtifactPreviewProps) => {
  // 拉取中 → spinner
  if (loading) return <Loader />;

  // 出错 → 友好提示（不白屏）
  if (error) {
    return (
      <div className="flex h-full flex-col items-center justify-center gap-1.5">
        <p className="text-sm font-medium text-destructive">预览失败</p>
        <p className="max-w-[80%] text-center text-muted-foreground [overflow-wrap:anywhere]">{error}</p>
      </div>
    );
  }

  // 未就绪 → 不渲染（抽屉关闭瞬间目标已置空）
  if (!blob) return null;

  // 就绪 → Suspense 懒加载渲染器（blob/filename 变化由 viewer 内部 effect 重建实例）
  return (
    <Suspense fallback={<Loader />}>
      <JitArtifactViewer blob={blob} filename={filename} />
    </Suspense>
  );
};

export default ArtifactPreview;

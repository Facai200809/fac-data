/**
 * 产物域 IPC 封装 —— IPC 归口层。
 * 按领域红线：前端只有本层允许调用 Tauri IPC（invoke / opener 插件），
 * stores / components 一律 import 这里的函数。
 * AppError{code,message} 统一包装为带语义的 Error（复用 lib/agent 的 call 风格）。
 */
import { invoke } from "@tauri-apps/api/core";
import { openPath } from "@tauri-apps/plugin-opener";

/** AppError 形状守卫：后端 command Err 序列化为 { code, message } */
function isAppError(e: unknown): e is { code: string; message: string } {
  return typeof e === "object" && e !== null && "code" in e && "message" in e;
}

/** lib 层统一错误包装：语义化 Error（含错误码前缀），不让原始错误裸抛 UI 层 */
async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(cmd, args);
  } catch (err) {
    if (isAppError(err)) {
      throw new Error(`[${err.code}] ${err.message}`);
    }
    throw new Error(`调用 ${cmd} 失败: ${String(err)}`);
  }
}

/** 读取产物全文：workspace_root 为项目本地文件夹绝对路径，filename 为 .fac/outputs/ 下纯文件名 */
export function readArtifact(workspaceRoot: string, filename: string): Promise<string> {
  return call<string>("artifact_read", { workspaceRoot, filename });
}

/** 用系统默认应用打开本地文件（产物抽屉"系统打开"入口；path 为完整绝对路径） */
export function openArtifactExternally(fullPath: string): Promise<void> {
  return openPath(fullPath);
}

/** filename 后缀 → MIME 映射（blob 构造与 jit-viewer 类型识别用；未知后缀回退 text/plain） */
export function mimeByFilename(filename: string): string {
  const ext = filename.slice(filename.lastIndexOf(".") + 1).toLowerCase();
  const map: Record<string, string> = {
    md: "text/markdown",
    markdown: "text/markdown",
    html: "text/html",
    htm: "text/html",
    csv: "text/csv",
    json: "application/json",
    txt: "text/plain",
    pdf: "application/pdf",
    png: "image/png",
    jpg: "image/jpeg",
    jpeg: "image/jpeg",
    gif: "image/gif",
    webp: "image/webp",
    svg: "image/svg+xml",
    mp4: "video/mp4",
    mp3: "audio/mpeg",
    wav: "audio/wav",
    xlsx: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    docx: "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    pptx: "application/vnd.openxmlformats-officedocument.presentationml.presentation",
  };
  return map[ext] ?? "text/plain";
}

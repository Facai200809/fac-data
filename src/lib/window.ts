/**
 * 窗口控制 —— IPC 归口层。
 * 按领域红线：前端只有本层允许直接调用 Tauri API，
 * 组件/页面一律 import 这里的函数。
 */
import { getCurrentWindow } from "@tauri-apps/api/window";

/** 最小化主窗口 */
export function minimizeWindow(): void {
  void getCurrentWindow().minimize();
}

/** 切换最大化/还原 */
export function toggleMaximizeWindow(): void {
  void getCurrentWindow().toggleMaximize();
}

/** 关闭主窗口 */
export function closeWindow(): void {
  void getCurrentWindow().close();
}

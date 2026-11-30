/**
 * 文件夹/文件选择 —— IPC 归口层。
 * 按领域红线：前端只有本层允许直接调用 Tauri API，
 * 组件/页面一律 import 这里的函数。
 */
import { open } from "@tauri-apps/plugin-dialog";

/** 数据文件选择过滤器（xlsx/xls/csv/json，与导入管道支持格式一致） */
const DATA_FILE_FILTERS = [{ name: "数据文件", extensions: ["xlsx", "xls", "csv", "json"] }];

/** 打开系统文件夹选择器，返回所选文件夹绝对路径；取消返回 null */
export async function pickFolder(title = "选择文件夹"): Promise<string | null> {
  const selected = await open({ directory: true, multiple: false, title });
  return typeof selected === "string" ? selected : null;
}

/** 打开系统文件选择器（数据文件格式），返回所选文件绝对路径；取消返回 null */
export async function pickDataFile(title = "选择数据文件"): Promise<string | null> {
  const selected = await open({ directory: false, multiple: false, title, filters: DATA_FILE_FILTERS });
  return typeof selected === "string" ? selected : null;
}

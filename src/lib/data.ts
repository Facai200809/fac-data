/**
 * 数据源域 IPC 封装 —— IPC 归口层。
 * 按领域红线：前端只有本层允许调用 Tauri IPC / dialog 插件，
 * pages / stores 一律 import 这里的函数，页面零直接插件引用。
 * AppError{code,message} 统一包装为带语义的 Error（锁冲突等给可展示文案）。
 */
import { invoke } from "@tauri-apps/api/core";

import type {
  ConnectionDto,
  DataSourceDto,
  FacStatus,
  ImportReportDto,
  NewConnection,
  QueryTableDto,
  TableDto,
  TableNamespace,
} from "@/types/data";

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

/** 确保项目 .fac 就绪（幂等；含 manifest 对账），返回状态（表数/连接数） */
export function facOpen(workspace: string): Promise<FacStatus> {
  return call<FacStatus>("fac_open", { workspace });
}

/** 表列表（manifest 登记项，含血缘与行数） */
export function facListTables(workspace: string): Promise<TableDto[]> {
  return call<TableDto[]>("fac_list_tables", { workspace });
}

/** 表预览（前 N 行；limit 缺省 20） */
export function facPreviewTable(
  workspace: string,
  table: string,
  namespace: TableNamespace,
  limit?: number,
): Promise<QueryTableDto> {
  return call<QueryTableDto>("fac_preview_table", { workspace, table, namespace, limit: limit ?? null });
}

/** 删表（物理 DROP + manifest 同步；origin 文件保留可重导入） */
export function facDropTable(workspace: string, table: string, namespace: TableNamespace): Promise<void> {
  return call<void>("fac_drop_table", { workspace, table, namespace });
}

/** 数据源列表（manifest 登记条目；rowCount join tables 现算，表已失效为 null） */
export function facListDatasources(workspace: string): Promise<DataSourceDto[]> {
  return call<DataSourceDto[]>("fac_list_datasources", { workspace });
}

/**
 * 新建数据源（文件路径由调用方（导入对话框）经 lib/dialog 选定）：
 * 自动建表 + manifest 注册 + 数据源登记；归一化表名已存在报错（更新走 facUpdateDatasource）。
 * sheet 仅 xlsx/xls 生效；name/alias 为数据源登记命名（可空，后端派生缺省）。
 */
export function facImportFile(
  workspace: string,
  path: string,
  opts?: { sheet?: string; name?: string; alias?: string },
): Promise<ImportReportDto> {
  return call<ImportReportDto>("fac_import_file", {
    workspace,
    path,
    sheet: opts?.sheet ?? null,
    name: opts?.name ?? null,
    alias: opts?.alias ?? null,
  });
}

/**
 * 更新数据源（重新导入语义，文件路径由调用方经 lib/dialog 重新选定）：
 * 按登记 id 定位 → 用所选文件 DROP + 重建对应表 → manifest 同步刷新；
 * id/name/alias 等登记信息保留，血缘与行数/列以新文件为准。
 */
export function facUpdateDatasource(workspace: string, id: string, path: string): Promise<void> {
  return call<void>("fac_update_datasource", { workspace, id, path });
}

/** 新增外部连接（密码现场加密落盘；本期仅注册不连接） */
export function facAddConnection(workspace: string, input: NewConnection): Promise<ConnectionDto> {
  return call<ConnectionDto>("fac_add_connection", { workspace, input });
}

/** 外部连接列表（脱敏：仅非敏感参数 + 凭证状态） */
export function facListConnections(workspace: string): Promise<ConnectionDto[]> {
  return call<ConnectionDto[]>("fac_list_connections", { workspace });
}

/** 删除外部连接（密文文件 + manifest 同步移除） */
export function facRemoveConnection(workspace: string, id: string): Promise<void> {
  return call<void>("fac_remove_connection", { workspace, id });
}

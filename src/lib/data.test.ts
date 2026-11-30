/**
 * lib/data IPC 封装测试：mock 掉 invoke 与 dialog 插件，
 * 验证 command 名、入参映射、错误包装。不发真实 IPC。
 */
import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn(),
}));

import { invoke } from "@tauri-apps/api/core";
import {
  facAddConnection,
  facDropTable,
  facImportFile,
  facListConnections,
  facListDatasources,
  facListTables,
  facOpen,
  facPreviewTable,
  facRemoveConnection,
  facUpdateDatasource,
} from "@/lib/data";

const invokeMock = vi.mocked(invoke);

beforeEach(() => {
  invokeMock.mockReset();
});

describe("lib/data IPC 封装", () => {
  it("facOpen 传 workspace 参数", async () => {
    invokeMock.mockResolvedValueOnce({ tables: 0, connections: 0 });
    await facOpen("/tmp/ws");
    expect(invokeMock).toHaveBeenCalledWith("fac_open", { workspace: "/tmp/ws" });
  });

  it("facListTables / facListConnections 传 workspace", async () => {
    invokeMock.mockResolvedValueOnce([]);
    await facListTables("/tmp/ws");
    expect(invokeMock).toHaveBeenCalledWith("fac_list_tables", { workspace: "/tmp/ws" });

    invokeMock.mockResolvedValueOnce([]);
    await facListConnections("/tmp/ws");
    expect(invokeMock).toHaveBeenCalledWith("fac_list_connections", { workspace: "/tmp/ws" });
  });

  it("facPreviewTable 传 table/namespace/limit", async () => {
    invokeMock.mockResolvedValueOnce({ columns: [], rows: [], totalMatched: 0, truncated: false });
    await facPreviewTable("/tmp/ws", "sales", "origin", 50);
    expect(invokeMock).toHaveBeenCalledWith("fac_preview_table", {
      workspace: "/tmp/ws",
      table: "sales",
      namespace: "origin",
      limit: 50,
    });
  });

  it("facDropTable 传 table/namespace", async () => {
    invokeMock.mockResolvedValueOnce(null);
    await facDropTable("/tmp/ws", "sales", "origin");
    expect(invokeMock).toHaveBeenCalledWith("fac_drop_table", {
      workspace: "/tmp/ws",
      table: "sales",
      namespace: "origin",
    });
  });

  it("facImportFile 新建导入（文件选择归口对话框层）", async () => {
    invokeMock.mockResolvedValueOnce({
      table: "data",
      namespace: "origin",
      rowCount: 3,
      columns: [],
      datasourceId: "d1",
    });
    const report = await facImportFile("/tmp/ws", "/tmp/ext/data.csv", {
      sheet: "Sheet2",
      name: "销售数据",
      alias: "2026 销售",
    });
    expect(invokeMock).toHaveBeenCalledWith("fac_import_file", {
      workspace: "/tmp/ws",
      path: "/tmp/ext/data.csv",
      sheet: "Sheet2",
      name: "销售数据",
      alias: "2026 销售",
    });
    expect(report.table).toBe("data");
    expect(report.datasourceId).toBe("d1");
  });

  it("facUpdateDatasource 传 workspace、登记 id 与重选文件路径", async () => {
    invokeMock.mockResolvedValueOnce(null);
    await facUpdateDatasource("/tmp/ws", "d1", "/tmp/new/data.csv");
    expect(invokeMock).toHaveBeenCalledWith("fac_update_datasource", {
      workspace: "/tmp/ws",
      id: "d1",
      path: "/tmp/new/data.csv",
    });
  });

  it("facListDatasources 传 workspace", async () => {
    invokeMock.mockResolvedValueOnce([]);
    await facListDatasources("/tmp/ws");
    expect(invokeMock).toHaveBeenCalledWith("fac_list_datasources", { workspace: "/tmp/ws" });
  });

  it("facAddConnection / facRemoveConnection 传连接参数", async () => {
    invokeMock.mockResolvedValueOnce({ id: "c1", kind: "postgres", host: "h", port: 5432, database: "d", user: "u", secretState: "ok" });
    const conn = await facAddConnection("/tmp/ws", {
      kind: "postgres",
      host: "h",
      port: 5432,
      database: "d",
      user: "u",
      secret: "p",
    });
    expect(invokeMock).toHaveBeenCalledWith("fac_add_connection", {
      workspace: "/tmp/ws",
      input: { kind: "postgres", host: "h", port: 5432, database: "d", user: "u", secret: "p" },
    });
    expect(conn.secretState).toBe("ok");

    invokeMock.mockResolvedValueOnce(null);
    await facRemoveConnection("/tmp/ws", "c1");
    expect(invokeMock).toHaveBeenCalledWith("fac_remove_connection", { workspace: "/tmp/ws", id: "c1" });
  });

  it("AppError{code,message} 包装为带语义前缀的 Error", async () => {
    invokeMock.mockRejectedValueOnce({ code: "invalid_path", message: "数据库文件已被外部工具占用" });
    await expect(facOpen("/tmp/ws")).rejects.toThrow("[invalid_path] 数据库文件已被外部工具占用");
  });
});

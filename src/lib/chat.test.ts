/**
 * lib/chat IPC 封装测试：mock 掉 invoke，验证 command 名、入参映射与错误包装。
 * 不发真实 IPC。
 */
import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
}));

import { invoke } from "@tauri-apps/api/core";
import { appendMessage, createProject, listMessages, listProjects } from "@/lib/chat";

const invokeMock = vi.mocked(invoke);

beforeEach(() => {
  invokeMock.mockReset();
});

describe("lib/chat IPC 封装", () => {
  it("project_list 不带参数调用", async () => {
    invokeMock.mockResolvedValueOnce([]);
    await listProjects();
    expect(invokeMock).toHaveBeenCalledWith("project_list", undefined);
  });

  it("createProject 以 input 打包入参", async () => {
    invokeMock.mockResolvedValueOnce({ id: "p1", name: "demo", path: "/tmp/demo", createdAt: "", updatedAt: "" });
    await createProject({ path: "/tmp/demo" });
    expect(invokeMock).toHaveBeenCalledWith("project_create", { input: { path: "/tmp/demo", name: undefined } });
  });

  it("listMessages 以 input 打包分页游标", async () => {
    invokeMock.mockResolvedValueOnce([]);
    await listMessages({ conversationId: "c1", beforeSeq: 3, limit: 2 });
    expect(invokeMock).toHaveBeenCalledWith("message_list", {
      input: { conversationId: "c1", beforeSeq: 3, limit: 2 },
    });
  });

  it("appendMessage 以 input 打包消息内容", async () => {
    invokeMock.mockResolvedValueOnce({ id: "m1", conversationId: "c1", seq: 1, role: "user", content: "hi", createdAt: "" });
    await appendMessage({ conversationId: "c1", content: "hi" });
    expect(invokeMock).toHaveBeenCalledWith("message_append", {
      input: { conversationId: "c1", content: "hi" },
    });
  });

  it("AppError{code,message} 包装为带语义前缀的 Error", async () => {
    invokeMock.mockRejectedValueOnce({ code: "duplicate_path", message: "项目路径已存在: /tmp/demo" });
    await expect(createProject({ path: "/tmp/demo" })).rejects.toThrow(
      "[duplicate_path] 项目路径已存在: /tmp/demo",
    );
  });

  it("未知错误包装为带 command 名的 Error", async () => {
    invokeMock.mockRejectedValueOnce("boom");
    await expect(listProjects()).rejects.toThrow("调用 project_list 失败");
  });
});

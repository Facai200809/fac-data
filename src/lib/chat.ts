/**
 * 会话域 IPC 封装 —— IPC 归口层。
 * 按领域红线：前端只有本层允许调用 Tauri IPC（invoke），
 * stores / components 一律 import 这里的函数。
 * AppError{code,message} 统一包装为带语义的 Error，不让原始错误裸抛 UI 层。
 */
import { invoke } from "@tauri-apps/api/core";

import type { ConversationDto, MessageDto, ProjectDto } from "@/types/chat";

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

/** 全量项目列表（按创建时间升序） */
export function listProjects(): Promise<ProjectDto[]> {
  return call<ProjectDto[]>("project_list");
}

/** 创建项目：path 为已存在的本地文件夹绝对路径；name 为空则服务端取目录名兜底 */
export function createProject(input: { path: string; name?: string }): Promise<ProjectDto> {
  return call<ProjectDto>("project_create", { input });
}

/** 项目改名 */
export function updateProject(input: { id: string; name: string }): Promise<ProjectDto> {
  return call<ProjectDto>("project_update", { input });
}

/** 删除项目（级联删除其下会话与消息） */
export function deleteProject(id: string): Promise<void> {
  return call<void>("project_delete", { id });
}

/** 指定项目下的会话列表（按更新时间倒序） */
export function listConversations(projectId: string): Promise<ConversationDto[]> {
  return call<ConversationDto[]>("conversation_list", { projectId });
}

/** 创建会话：title 为空则默认"新对话" */
export function createConversation(input: { projectId: string; title?: string }): Promise<ConversationDto> {
  return call<ConversationDto>("conversation_create", { input });
}

/** 删除会话（级联删除消息） */
export function deleteConversation(id: string): Promise<void> {
  return call<void>("conversation_delete", { id });
}

/** 分页拉取消息（升序返回；beforeSeq 为向上翻页游标，缺省从最新往回取） */
export function listMessages(input: { conversationId: string; beforeSeq?: number; limit?: number }): Promise<MessageDto[]> {
  return call<MessageDto[]>("message_list", { input });
}

/** 追加一条用户消息并落库 */
export function appendMessage(input: { conversationId: string; content: string }): Promise<MessageDto> {
  return call<MessageDto>("message_append", { input });
}

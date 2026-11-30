/**
 * 智能体域类型：Rust shared::dto::agent 的 TS 镜像（ADR-008）。
 * 字段名与 serde rename_all = "camelCase" 序列化结果一一对应；
 * AgentEvent 为 tag = "type" 可辨识联合，事件经 Tauri event 主题 agent://event/{conversationId} 推送。
 */
import type { MessageDto } from "@/types/chat";

/** 会话场景（与 Rust shared::scene::Scene 对齐）：问数 / 看板 / 报表 */
export type Scene = "ask" | "dashboard" | "report";

/** 循环结束原因（终态唯一：loopFinished 的 reason） */
export type FinishReason = "answer" | "stuck" | "cancelled" | "error";

/** 工具调用信息（事件负载与 toolCalls 落库 JSON 共用形状） */
export interface ToolCallInfo {
  id: string;
  name: string;
  args: unknown;
}

/** 循环事件可辨识联合（serde tag = "type"） */
export type AgentEvent =
  | { type: "loopStarted"; conversationId: string; scene: Scene }
  | { type: "loopStep"; conversationId: string; step: number }
  | { type: "tokenDelta"; conversationId: string; delta: string }
  | { type: "reasoningDelta"; conversationId: string; delta: string }
  | { type: "toolCallStarted"; conversationId: string; call: ToolCallInfo }
  | { type: "toolCallFinished"; conversationId: string; callId: string; outputSummary: string }
  | { type: "loopFinished"; conversationId: string; reason: FinishReason; message: string }
  | { type: "conversationRenamed"; conversationId: string; title: string };

/** 服务商配置 DTO（conf_provider 行；apiKey 原样返回供设置页编辑，不上传） */
export interface ProviderDto {
  id: string;
  name: string;
  /** genai 命名空间；null = 裸模型名 */
  namespace: string | null;
  baseUrl: string | null;
  apiKey: string | null;
  createdAt: string;
  updatedAt: string;
}

/** 服务商保存入参（id = null 新建 / 有值更新） */
export interface ConfProviderInput {
  id?: string | null;
  name: string;
  namespace?: string | null;
  baseUrl?: string | null;
  apiKey?: string | null;
}

/** 模型配置 DTO（conf_model 行） */
export interface ModelDto {
  id: string;
  providerId: string;
  /** 模型名（不带命名空间前缀） */
  modelName: string;
  contextWindow: number;
  temperature: number | null;
  /** 默认模型标记（全局唯一；prompt bar 初始选中值，发送可临时指定其他模型） */
  isDefault: boolean;
  updatedAt: string;
}

/** 模型保存入参（id = null 新建 / 有值更新） */
export interface ConfModelInput {
  id?: string | null;
  providerId: string;
  modelName: string;
  contextWindow?: number;
  temperature?: number | null;
}

/** 可用模型列表拉取入参（modelHint 仅供后端解析适配器/默认端点） */
export interface LlmModelsListInput {
  modelHint: string;
  baseUrl?: string | null;
  apiKey?: string | null;
}

/** agent_send 出参：用户消息已落库、循环已在后台启动（镜像 AgentSendOutput） */
export interface AgentSendOutput {
  conversationId: string;
  userMessage: MessageDto;
}

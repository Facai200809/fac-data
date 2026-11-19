/**
 * 会话域类型：Rust shared::dto::chat 的 TS 镜像。
 * 字段名与 serde rename_all = "camelCase" 序列化结果一一对应，
 * 时间字段为 RFC3339 字符串。
 */

/** 项目：对应一个本地 workspace 文件夹（镜像 ProjectDto） */
export interface ProjectDto {
  id: string;
  name: string;
  /** workspace 文件夹绝对路径 */
  path: string;
  createdAt: string;
  updatedAt: string;
}

/** 会话（镜像 ConversationDto） */
export interface ConversationDto {
  id: string;
  projectId: string;
  title: string;
  /** genai resolver 形式，如 "deepseek:deepseek-chat"；一期不可改 */
  model: string;
  status: "active" | "archived";
  createdAt: string;
  updatedAt: string;
}

/** 消息（镜像 MessageDto） */
export interface MessageDto {
  id: string;
  conversationId: string;
  /** 会话内单调递增序号（分页游标） */
  seq: number;
  /** system | user | assistant | tool | summary */
  role: "system" | "user" | "assistant" | "tool" | "summary";
  content: string;
  /** 模型发起的工具调用数组；user 消息恒为 null */
  toolCalls: unknown[] | null;
  /** role=tool 时对应的调用 id */
  toolCallId: string | null;
  /** assistant 思维链正文（m0004 落库）；null = 无 reasoning */
  reasoning: string | null;
  status: "complete" | "truncated";
  /** 仅 role=summary：压缩检查点覆盖到的最大 seq（ADR-009 预留） */
  compactedUptoSeq: number | null;
  createdAt: string;
}

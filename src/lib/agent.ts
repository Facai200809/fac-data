/**
 * 智能体域 IPC 封装 —— IPC 归口层。
 * 按领域红线：前端只有本层允许调用 Tauri IPC（invoke / listen），
 * stores / components 一律 import 这里的函数。
 * AppError{code,message} 统一包装为带语义的 Error（复用 lib/chat 的 call 风格）。
 */
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

import type {
  AgentEvent,
  AgentSendOutput,
  ConfModelInput,
  ConfProviderInput,
  LlmModelsListInput,
  ModelDto,
  ProviderDto,
  Scene,
} from "@/types/agent";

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

/** 发送用户消息并启动智能体循环（后台执行，过程与结果经事件流回传）；
    modelId 为 prompt bar 选择的模型（conf_model.id），null 用默认模型 */
export function sendAgentMessage(input: {
  conversationId: string;
  text: string;
  scene: Scene;
  modelId?: string | null;
}): Promise<AgentSendOutput> {
  return call<AgentSendOutput>("agent_send", { input });
}

/** 取消进行中的循环（信号式；终态以 loopFinished 事件为准） */
export function cancelAgent(conversationId: string): Promise<void> {
  return call<void>("agent_cancel", { conversationId });
}

/** 订阅指定会话的循环事件流（主题按会话隔离）；返回 unlisten 清理函数 */
export function listenAgentEvents(
  conversationId: string,
  handler: (event: AgentEvent) => void,
): Promise<UnlistenFn> {
  return listen<AgentEvent>(`agent://event/${conversationId}`, (ev) => handler(ev.payload)).catch(
    (err) => {
      throw new Error(`订阅智能体事件失败: ${String(err)}`);
    },
  );
}

/** 服务商列表（conf_provider 全量） */
export function listProviders(): Promise<ProviderDto[]> {
  return call<ProviderDto[]>("conf_provider_list");
}

/** 保存服务商（id = null 新建 / 有值更新） */
export function saveProvider(input: ConfProviderInput): Promise<ProviderDto> {
  return call<ProviderDto>("conf_provider_save", { input });
}

/** 删除服务商（其下模型行级联删除） */
export function deleteProvider(id: string): Promise<void> {
  return call<void>("conf_provider_delete", { id });
}

/** 模型列表（conf_model 全量，按更新时间倒序） */
export function listModels(): Promise<ModelDto[]> {
  return call<ModelDto[]>("conf_model_list");
}

/** 保存模型（id = null 新建 / 有值更新；provider 必须存在） */
export function saveModel(input: ConfModelInput): Promise<ModelDto> {
  return call<ModelDto>("conf_model_save", { input });
}

/** 删除模型 */
export function deleteModel(id: string): Promise<void> {
  return call<void>("conf_model_delete", { id });
}

/** 设为默认模型（单选；prompt bar 未指定模型时的兜底配置） */
export function setDefaultModel(id: string): Promise<void> {
  return call<void>("conf_model_set_default", { id });
}

/** 拉取服务商可用模型列表（升序去重；用表单当前 key/端点，无需先保存配置） */
export function listLlmModels(input: LlmModelsListInput): Promise<string[]> {
  return call<string[]>("llm_models_list", { input });
}

/**
 * Provider 预设清单与 model 字符串组装/解析。
 * 背景约束：后端 store 与 genai 只认 "namespace::model" 或裸模型名字符串
 * （genai 命名空间用双冒号且小写，如 zai::glm-4.6 / zai_coding::glm-4.6；
 *   单冒号或不认识的适配器前缀会兜底到 Ollama——用户手填极易踩坑）。
 * 本模块把"选 provider + 填模型名"两段式 UI 与该字符串互转，前端唯一汇口。
 */

/** Provider 预设（settings 页下拉选项） */
export interface ProviderPreset {
  /** 稳定标识（存 UI 态；不出端） */
  id: string;
  /** 下拉显示名 */
  label: string;
  /** 一句话说明（面向非专业用户） */
  hint: string;
  /** genai model 前缀组装函数入参；null = 裸模型名 */
  namespace: string | null;
  /** API Key 环境变量提示；null = 无需 Key（本地 Ollama） */
  apiKeyEnv: string | null;
  /** 是否需要自定义端点输入框 */
  needsBaseUrl: boolean;
}

/** 预设清单（顺序即下拉顺序；智谱系置顶——当前主力用户） */
export const PROVIDER_PRESETS: ProviderPreset[] = [
  {
    id: "zai-coding",
    label: "智谱 GLM Coding Plan",
    hint: "智谱官方编码套餐（z.ai）。填 API Key 即用，无需配置端点。",
    namespace: "zai_coding",
    apiKeyEnv: "ZAI_API_KEY",
    needsBaseUrl: false,
  },
  {
    id: "zai",
    label: "智谱 GLM 开放平台",
    hint: "z.ai 开放平台普通 API Key。国内 bigmodel.bigmodel.cn 用户请选下方“自定义 OpenAI 兼容端点”。",
    namespace: "zai",
    apiKeyEnv: "ZAI_API_KEY",
    needsBaseUrl: false,
  },
  {
    id: "deepseek",
    label: "DeepSeek",
    hint: "DeepSeek 官方 API。",
    namespace: "deepseek",
    apiKeyEnv: "DEEPSEEK_API_KEY",
    needsBaseUrl: false,
  },
  {
    id: "openai",
    label: "OpenAI",
    hint: "OpenAI 官方 API（gpt 系列模型）。",
    namespace: "openai",
    apiKeyEnv: "OPENAI_API_KEY",
    needsBaseUrl: false,
  },
  {
    id: "anthropic",
    label: "Anthropic",
    hint: "Claude 系列模型。",
    namespace: "anthropic",
    apiKeyEnv: "ANTHROPIC_API_KEY",
    needsBaseUrl: false,
  },
  {
    id: "gemini",
    label: "Google Gemini",
    hint: "Gemini 系列模型。",
    namespace: "gemini",
    apiKeyEnv: "GEMINI_API_KEY",
    needsBaseUrl: false,
  },
  {
    id: "ollama",
    label: "本地 Ollama",
    hint: "本机已运行 Ollama 时零配置可用，无需 API Key。",
    namespace: "ollama",
    apiKeyEnv: null,
    needsBaseUrl: false,
  },
  {
    id: "custom",
    label: "自定义 OpenAI 兼容端点",
    hint: "中转站、国内智谱开放平台（https://open.bigmodel.cn/api/paas/v4/）等 OpenAI 兼容服务。",
    namespace: "openai",
    apiKeyEnv: null,
    needsBaseUrl: true,
  },
];

/** 按 id 取预设；未知 id 回退 custom */
export function getPreset(id: string): ProviderPreset {
  return PROVIDER_PRESETS.find((p) => p.id === id) ?? PROVIDER_PRESETS[PROVIDER_PRESETS.length - 1];
}

/**
 * 组装"拉取可用模型列表"的 model hint："{namespace}::list"。
 * 后端仅用命名空间前缀解析适配器与默认端点，"list" 是占位名，不发生真实对话请求。
 */
export function buildModelListHint(providerId: string): string {
  const preset = getPreset(providerId);
  return `${preset.namespace ?? "openai"}::list`;
}

/**
 * 组装 genai model 字符串：namespace::model（命名空间小写双冒号）。
 * custom 预设走 openai:: 命名空间 + 用户填的 baseUrl。
 */
export function buildModelValue(providerId: string, modelName: string): string {
  const preset = getPreset(providerId);
  const name = modelName.trim();
  if (!preset.namespace) return name;
  return `${preset.namespace}::${name}`;
}

/**
 * 解析已保存的 model 字符串回 UI 两段式。
 * - "zai_coding::glm-5.3-flash" → { providerId: "zai-coding", modelName: "glm-5.3-flash" }
 * - "zai::glm-4.6" / "deepseek::deepseek-chat" → 对应预设
 * - 裸模型名（glm-5.3-flash / deepseek-chat / gpt-4o）→ 按前缀猜预设，方便旧配置回显
 * - 无法识别（如历史错误值 "Glm:glm-5.3-flash"）→ custom，modelName 保留原串，用户重选即可
 */
export function parseModelValue(model: string): { providerId: string; modelName: string } {
  const value = model.trim();
  const nsMatch = /^([a-z0-9_]+)::(.+)$/.exec(value);
  if (nsMatch) {
    const ns = nsMatch[1];
    const name = nsMatch[2];
    const preset = PROVIDER_PRESETS.find((p) => p.namespace === ns && !p.needsBaseUrl);
    if (preset) return { providerId: preset.id, modelName: name };
    // 已知命名空间但不在预设（如 together::）→ custom 保留原串
    return { providerId: "custom", modelName: value };
  }
  // 兼容旧单冒号格式 "deepseek:deepseek-chat"（仅当前缀认识时拆分）
  const legacyMatch = /^([a-z]+):(.+)$/.exec(value);
  if (legacyMatch) {
    const preset = PROVIDER_PRESETS.find((p) => p.namespace === legacyMatch[1] && !p.needsBaseUrl);
    if (preset) return { providerId: preset.id, modelName: legacyMatch[2] };
  }
  // 裸模型名按前缀猜（glm → 智谱开放平台，与 genai from_model 启发式一致）
  if (value.startsWith("glm")) return { providerId: "zai", modelName: value };
  if (value.startsWith("deepseek-")) return { providerId: "deepseek", modelName: value };
  if (value.startsWith("gpt") || value.startsWith("o1") || value.startsWith("o3")) {
    return { providerId: "openai", modelName: value };
  }
  if (value.startsWith("claude")) return { providerId: "anthropic", modelName: value };
  if (value.startsWith("gemini")) return { providerId: "gemini", modelName: value };
  if (value) return { providerId: "custom", modelName: value };
  return { providerId: "zai-coding", modelName: "" };
}

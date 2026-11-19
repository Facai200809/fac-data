/**
 * lib/providers 测试：model 字符串组装与反解（genai namespace::model 格式契约）。
 */
import { describe, expect, it } from "vitest";

import { buildModelValue, getPreset, parseModelValue, PROVIDER_PRESETS } from "@/lib/providers";

describe("buildModelValue", () => {
  it("预设预设拼 namespace::model", () => {
    expect(buildModelValue("zai-coding", "glm-5.3-flash")).toBe("zai_coding::glm-5.3-flash");
    expect(buildModelValue("zai", "glm-4.6")).toBe("zai::glm-4.6");
    expect(buildModelValue("deepseek", "deepseek-chat")).toBe("deepseek::deepseek-chat");
    // custom 预设走 openai 命名空间（OpenAI 兼容协议）
    expect(buildModelValue("custom", "glm-4.6")).toBe("openai::glm-4.6");
    // ollama 无需 Key 但仍有命名空间
    expect(buildModelValue("ollama", "qwen3:8b")).toBe("ollama::qwen3:8b");
  });

  it("模型名与空白去除", () => {
    expect(buildModelValue("zai", "  glm-4.6  ")).toBe("zai::glm-4.6");
  });
});

describe("parseModelValue", () => {
  it("命名空间格式反解为对应预设", () => {
    expect(parseModelValue("zai_coding::glm-5.3-flash")).toEqual({
      providerId: "zai-coding",
      modelName: "glm-5.3-flash",
    });
    expect(parseModelValue("deepseek::deepseek-chat")).toEqual({
      providerId: "deepseek",
      modelName: "deepseek-chat",
    });
  });

  it("兼容旧单冒号格式（历史配置回显）", () => {
    expect(parseModelValue("deepseek:deepseek-chat")).toEqual({
      providerId: "deepseek",
      modelName: "deepseek-chat",
    });
  });

  it("裸模型名按前缀猜预设（与 genai from_model 启发式一致）", () => {
    expect(parseModelValue("glm-5.3-flash")).toEqual({ providerId: "zai", modelName: "glm-5.3-flash" });
    expect(parseModelValue("gpt-4o")).toEqual({ providerId: "openai", modelName: "gpt-4o" });
    expect(parseModelValue("claude-sonnet-4")).toEqual({ providerId: "anthropic", modelName: "claude-sonnet-4" });
  });

  it("无法识别的值（如历史错误配置 Glm:...）落 custom 并保留原串", () => {
    expect(parseModelValue("Glm:glm-5.3-flash")).toEqual({
      providerId: "custom",
      modelName: "Glm:glm-5.3-flash",
    });
  });

  it("空值回默认预设（zai-coding）且模型名为空", () => {
    expect(parseModelValue("")).toEqual({ providerId: "zai-coding", modelName: "" });
  });
});

describe("预设清单", () => {
  it("custom 预设需要 baseUrl 且走 openai 命名空间；ollama 无需 Key", () => {
    expect(getPreset("custom").needsBaseUrl).toBe(true);
    expect(getPreset("custom").namespace).toBe("openai");
    expect(getPreset("ollama").apiKeyEnv).toBeNull();
  });

  it("智谱系预设置顶且不带 baseUrl", () => {
    expect(PROVIDER_PRESETS[0].id).toBe("zai-coding");
    expect(PROVIDER_PRESETS[1].id).toBe("zai");
    for (const p of PROVIDER_PRESETS.slice(0, 2)) expect(p.needsBaseUrl).toBe(false);
  });
});

/**
 * 设置：模块化设置页（DripTabs 侧栏：服务商与模型 / MCP 连接器 / Skill 技能 / 用量统计 / 个人中心）。
 * 服务商与模型面板：provider 卡片网格（名称 / 命名空间 / 模型 chips / 默认徽标 / 配置|删除），
 * 新增与配置经对话框表单（编辑态内含模型管理：radio 单选设默认 + 获取可用模型勾选回填）。
 * conf_provider / conf_model 两表一对多；api_key 仅存本地 SQLite 不上传（领域红线 §4）。
 */
import { useEffect, useState, type ReactNode } from "react";
import { toast } from "@yusufceng1z/ding-react";
import { BarChart3, Blocks, Cpu, PlugZap, UserRound, type LucideIcon } from "lucide-react";
import { DripTabs, type DripTabItem } from "@/components/drip-tabs";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { useSystemStore } from "@/stores/system";
import {
  deleteModel,
  deleteProvider,
  listLlmModels,
  listModels,
  listProviders,
  saveModel,
  saveProvider,
  setDefaultModel,
} from "@/lib/agent";
import { PROVIDER_PRESETS } from "@/lib/providers";
import type { ModelDto, ProviderDto } from "@/types/agent";

const inputCls =
  "w-full rounded-lg border bg-background px-3 py-2 text-sm outline-none focus-visible:ring-2 focus-visible:ring-ring";

/** 占位面板（未实现模块统一形态） */
function SettingsPlaceholder({ icon: Icon, title, desc }: { icon: LucideIcon; title: string; desc: string }) {
  return (
    <div className="flex h-full flex-col items-center justify-center gap-3 text-center">
      <div className="flex size-12 items-center justify-center rounded-xl border bg-muted/50">
        <Icon className="size-6 text-muted-foreground" />
      </div>
      <h2 className="font-medium">{title}</h2>
      <p className="max-w-sm text-muted-foreground text-sm">{desc}</p>
    </div>
  );
}

/** 服务商编辑表单本地态 */
interface ProviderFormState {
  id: string | null;
  name: string;
  namespace: string;
  baseUrl: string;
  apiKey: string;
}

const emptyProviderForm = (): ProviderFormState => ({ id: null, name: "", namespace: "zai_coding", baseUrl: "", apiKey: "" });

/** 服务商卡片：名称 / 命名空间与 key 状态 / 模型 chips（前 2 个 + 溢出计数）/ 激活徽标 / 配置|删除 */
function ProviderCard({
  provider,
  models,
  onConfigure,
  onDelete,
}: {
  provider: ProviderDto;
  models: ModelDto[];
  onConfigure: () => void;
  onDelete: () => void;
}) {
  const activeModel = models.find((m) => m.isDefault);
  const chips = models.slice(0, 2);
  const extra = models.length - chips.length;
  return (
    <div
      className="group flex cursor-pointer flex-col gap-3 rounded-xl border bg-card p-4 transition-shadow hover:shadow-md"
      onClick={onConfigure}
      role="button"
      aria-label={`配置服务商 ${provider.name}`}
      tabIndex={0}
      onKeyDown={(e) => e.key === "Enter" && onConfigure()}
    >
      <div className="flex items-start justify-between gap-2">
        <div className="min-w-0">
          <h3 className="truncate font-medium">{provider.name}</h3>
          <p className="mt-0.5 truncate text-muted-foreground text-xs">
            {provider.namespace ?? "裸模型名"}
            {provider.apiKey ? " · 已配 key" : ""}
            {provider.baseUrl ? " · 自定义端点" : ""}
          </p>
        </div>
        {activeModel && (
          <span className="shrink-0 rounded-full bg-success/10 px-2 py-0.5 text-success text-xs">
            默认：{activeModel.modelName}
          </span>
        )}
      </div>

      {/* 模型 chips：最多展示 2 个，其余以 +N 汇总 */}
      <div className="flex min-h-6 flex-wrap items-center gap-1.5">
        {chips.map((m) => (
          <span
            className={`rounded-md border px-2 py-0.5 text-xs ${m.isDefault ? "border-success/40 bg-success/10 text-success" : "bg-muted/50"}`}
            key={m.id}
          >
            {m.modelName}
          </span>
        ))}
        {extra > 0 && (
          <span className="rounded-md border border-dashed px-2 py-0.5 text-muted-foreground text-xs">+{extra}</span>
        )}
        {models.length === 0 && <span className="text-muted-foreground text-xs">暂无模型</span>}
      </div>

      <div className="mt-auto flex items-center justify-end gap-1 border-t pt-2 text-xs">
        <button
          className="rounded-md px-2 py-1 outline-none transition-colors hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring"
          onClick={(e) => {
            e.stopPropagation();
            onConfigure();
          }}
          type="button"
        >
          配置
        </button>
        <span aria-hidden className="h-3 w-px bg-border" />
        <button
          className="rounded-md px-2 py-1 text-destructive/80 outline-none transition-colors hover:bg-destructive/10 hover:text-destructive focus-visible:ring-2 focus-visible:ring-ring"
          onClick={(e) => {
            e.stopPropagation();
            onDelete();
          }}
          type="button"
        >
          删除
        </button>
      </div>
    </div>
  );
}

/** 服务商配置对话框：新增/编辑共用表单；编辑态内含模型管理（设默认/删除/添加/获取可用模型）。
    反馈统一走 ding toast（成功/警告/错误），不再用页内横幅 */
function ProviderDialog({
  open,
  mode,
  provider,
  models,
  onClose,
  onSaved,
  onChanged,
}: {
  open: boolean;
  mode: "create" | "edit";
  provider: ProviderDto | null;
  models: ModelDto[];
  onClose: () => void;
  /** 服务商保存成功（父层刷新列表；create 成功后父层切换为 edit 态） */
  onSaved: (p: ProviderDto) => void;
  /** 模型增删/设默认后刷新列表 */
  onChanged: () => void;
}) {
  const [form, setForm] = useState<ProviderFormState>(emptyProviderForm());
  const [saving, setSaving] = useState(false);
  /** 模型行内新增与可用列表 */
  const [newModelName, setNewModelName] = useState("");
  const [newModelContextWindow, setNewModelContextWindow] = useState("");
  const [availableModels, setAvailableModels] = useState<string[] | null>(null);
  const [fetchingModels, setFetchingModels] = useState(false);

  // 打开时以目标 provider 初始化表单（create 为空白；provider 变化即重置）
  useEffect(() => {
    if (!open) return;
    setForm(
      provider
        ? {
            id: provider.id,
            name: provider.name,
            namespace: provider.namespace ?? "",
            baseUrl: provider.baseUrl ?? "",
            apiKey: provider.apiKey ?? "",
          }
        : emptyProviderForm(),
    );
    setAvailableModels(null);
    setNewModelName("");
    setNewModelContextWindow("");
  }, [open, provider]);

  const update = (patch: Partial<ProviderFormState>) => setForm((f) => ({ ...f, ...patch }));

  /** 保存服务商（新建或更新） */
  const handleSaveProvider = () => {
    const name = form.name.trim();
    if (!name) {
      toast.warning("服务商名称不能为空");
      return;
    }
    setSaving(true);
    void saveProvider({
      id: form.id,
      name,
      namespace: form.namespace.trim() || null,
      baseUrl: form.baseUrl.trim() || null,
      apiKey: form.apiKey.trim() || null,
    })
      .then((p) => {
        setSaving(false);
        toast.success(form.id ? "服务商已保存" : "服务商已创建");
        onSaved(p);
      })
      .catch((err) => {
        setSaving(false);
        toast.error("保存服务商失败", { description: err instanceof Error ? err.message : String(err) });
      });
  };

  /** 添加模型（挂在当前服务商下；contextWindow 可选） */
  const handleAddModel = () => {
    if (!provider) return;
    const modelName = newModelName.trim();
    if (!modelName) {
      toast.warning("模型名不能为空");
      return;
    }
    const contextWindow = newModelContextWindow.trim() ? Number(newModelContextWindow) : undefined;
    if (contextWindow != null && (!Number.isFinite(contextWindow) || contextWindow <= 0)) {
      toast.warning("上下文窗口必须为正整数");
      return;
    }
    void saveModel({ providerId: provider.id, modelName, contextWindow })
      .then(() => {
        setNewModelName("");
        setNewModelContextWindow("");
        toast.success(`模型已添加：${modelName}`);
        onChanged();
      })
      .catch((err) => {
        toast.error("添加模型失败", { description: err instanceof Error ? err.message : String(err) });
      });
  };

  /** 拉取当前服务商的可用模型列表（命名空间 ::list 占位，key/端点用表单当前值） */
  const handleFetchModels = () => {
    if (fetchingModels) return;
    const namespace = form.namespace.trim();
    if (!namespace) {
      toast.warning("请先填写命名空间（选预设即自动填充）");
      return;
    }
    setFetchingModels(true);
    void listLlmModels({
      modelHint: `${namespace}::list`,
      baseUrl: form.baseUrl.trim() || null,
      apiKey: form.apiKey.trim() || null,
    })
      .then((list) => {
        setAvailableModels(list);
        setFetchingModels(false);
        if (list.length === 0) {
          toast.warning("模型列表为空", { description: "请检查 API key 与接口地址是否正确" });
        }
      })
      .catch((err) => {
        setFetchingModels(false);
        setAvailableModels(null);
        toast.error("获取模型列表失败", { description: err instanceof Error ? err.message : String(err) });
      });
  };

  const editingModels = provider ? models.filter((m) => m.providerId === provider.id) : [];
  const canManageModels = mode === "edit" && provider != null;

  return (
    <Dialog
      onOpenChange={(o) => {
        if (!o) onClose();
      }}
      open={open}
    >
      <DialogContent className="flex max-h-[85vh] flex-col gap-4 overflow-y-auto sm:max-w-2xl">
        <DialogHeader>
          <DialogTitle>{mode === "create" ? "新增服务商" : `配置：${provider?.name ?? ""}`}</DialogTitle>
          <DialogDescription>
            命名空间决定 genai 请求协议与默认端点；API key 仅存本地 SQLite，不上传。
          </DialogDescription>
        </DialogHeader>

        {/* 服务商表单 */}
        <div className="grid gap-3">
          <label className="grid gap-1.5">
            <span className="text-sm">名称 *</span>
            <input
              className={inputCls}
              onChange={(e) => update({ name: e.target.value })}
              placeholder="如 智谱 GLM Coding Plan"
              value={form.name}
            />
          </label>
          <label className="grid gap-1.5">
            <span className="text-sm">命名空间（genai 适配器）</span>
            <select
              className={inputCls}
              onChange={(e) => {
                // 预设快捷填充命名空间；custom 预设对应 openai 兼容协议
                const ns = PROVIDER_PRESETS.find((p) => p.id === e.target.value)?.namespace;
                if (ns) update({ namespace: ns });
              }}
              value={PROVIDER_PRESETS.find((p) => p.namespace === form.namespace)?.id ?? ""}
            >
              <option value="" disabled>
                — 选择预设自动填充，或直接手填 —
              </option>
              {PROVIDER_PRESETS.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.label}（{p.namespace}）
                </option>
              ))}
            </select>
            <input
              className={inputCls}
              onChange={(e) => update({ namespace: e.target.value })}
              placeholder="zai_coding / zai / openai / anthropic / gemini / deepseek / ollama"
              value={form.namespace}
            />
            <span className="text-muted-foreground text-xs">
              留空表示用裸模型名（需自行保证端点正确）。
            </span>
          </label>
          <label className="grid gap-1.5">
            <span className="text-sm">自定义接口地址</span>
            <input
              className={inputCls}
              onChange={(e) => update({ baseUrl: e.target.value })}
              placeholder="留空走默认解析（中转站/国内平台填 OpenAI 兼容地址）"
              value={form.baseUrl}
            />
          </label>
          <label className="grid gap-1.5">
            <span className="text-sm">API key</span>
            <input
              autoComplete="off"
              className={inputCls}
              onChange={(e) => update({ apiKey: e.target.value })}
              placeholder="留空则读取环境变量"
              type="password"
              value={form.apiKey}
            />
          </label>
          <div className="flex items-center gap-3">
            <button
              className="inline-flex h-9 items-center rounded-lg bg-primary px-4 text-primary-foreground text-sm outline-none transition-colors hover:bg-primary/90 focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-not-allowed disabled:opacity-50"
              disabled={saving}
              onClick={handleSaveProvider}
              type="button"
            >
              {saving ? "保存中…" : form.id ? "保存" : "创建"}
            </button>
          </div>
        </div>

        {/* 模型管理（仅已保存的服务商） */}
        {canManageModels && (
          <div className="flex flex-col gap-2 border-t pt-4">
            <span className="text-sm">该服务商下的模型（勾选设为默认）</span>
            {editingModels.length === 0 && (
              <p className="text-muted-foreground text-xs">还没有模型，用下方输入框添加或"获取可用模型"勾选。</p>
            )}
            {editingModels.map((m) => (
              <div className="flex items-center gap-2 rounded-lg border px-3 py-1.5 text-sm" key={m.id}>
                <input
                  aria-label={`设为默认模型 ${m.modelName}`}
                  checked={m.isDefault}
                  className="accent-primary"
                  onChange={() => {
                    void setDefaultModel(m.id)
                      .then(() => {
                        toast.success(`已设为默认模型：${m.modelName}`);
                        onChanged();
                      })
                      .catch((err) =>
                        toast.error("设置默认模型失败", { description: err instanceof Error ? err.message : String(err) }),
                      );
                  }}
                  type="radio"
                />
                <span className="min-w-0 flex-1 truncate">{m.modelName}</span>
                <span className="shrink-0 text-muted-foreground text-xs">{m.contextWindow} tok</span>
                <button
                  aria-label={`删除模型 ${m.modelName}`}
                  className="shrink-0 text-muted-foreground hover:text-destructive"
                  onClick={() => {
                    void deleteModel(m.id)
                      .then(() => {
                        toast.success(`已删除模型：${m.modelName}`);
                        onChanged();
                      })
                      .catch((err) =>
                        toast.error("删除模型失败", { description: err instanceof Error ? err.message : String(err) }),
                      );
                  }}
                  type="button"
                >
                  ✕
                </button>
              </div>
            ))}

            <div className="mt-1 flex items-center gap-2">
              <input
                className={`${inputCls} h-8 flex-1 text-sm`}
                onChange={(e) => setNewModelName(e.target.value)}
                placeholder="模型名，如 glm-5.3-flash"
                value={newModelName}
              />
              <input
                className={`${inputCls} h-8 w-32 text-sm`}
                inputMode="numeric"
                onChange={(e) => setNewModelContextWindow(e.target.value)}
                placeholder="上下文 token"
                value={newModelContextWindow}
              />
              <button
                className="inline-flex h-8 shrink-0 items-center rounded-lg border px-3 text-xs outline-none transition-colors hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring"
                onClick={handleAddModel}
                type="button"
              >
                添加
              </button>
              <button
                className="inline-flex h-8 shrink-0 items-center rounded-lg border px-3 text-xs outline-none transition-colors hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-not-allowed disabled:opacity-50"
                disabled={fetchingModels}
                onClick={handleFetchModels}
                type="button"
              >
                {fetchingModels ? "获取中…" : "获取可用模型"}
              </button>
            </div>
            {availableModels && availableModels.length > 0 && (
              <div className="max-h-40 overflow-y-auto rounded-lg border p-1.5">
                {availableModels.map((name) => (
                  <label
                    className="flex cursor-pointer items-center gap-2 rounded-md px-2 py-1 text-sm hover:bg-accent"
                    key={name}
                  >
                    <input
                      checked={newModelName.trim() === name}
                      className="accent-primary"
                      onChange={() => setNewModelName(name)}
                      type="checkbox"
                    />
                    <span className="min-w-0 truncate">{name}</span>
                  </label>
                ))}
              </div>
            )}
          </div>
        )}
      </DialogContent>
    </Dialog>
  );
}

/** 服务商与模型面板：卡片网格 + 对话框配置 */
export function ProvidersPanel() {
  const [providers, setProviders] = useState<ProviderDto[]>([]);
  const [models, setModels] = useState<ModelDto[]>([]);
  /** 对话框状态：null 关闭；create 新增；edit 指定服务商 id */
  const [dialog, setDialog] = useState<{ mode: "create" } | { mode: "edit"; providerId: string } | null>(null);

  const reload = async () => {
    const [ps, ms] = await Promise.all([listProviders(), listModels()]);
    setProviders(ps);
    setModels(ms);
  };

  useEffect(() => {
    void reload().catch((err) => {
      toast.error("加载设置失败", { description: err instanceof Error ? err.message : String(err) });
    });
  }, []);

  const handleDeleteProvider = (id: string) => {
    void deleteProvider(id)
      .then(async () => {
        toast.success("服务商已删除");
        await reload();
        // 若正配置该服务商，关闭对话框
        setDialog((d) => (d?.mode === "edit" && d.providerId === id ? null : d));
      })
      .catch((err) => {
        toast.error("删除服务商失败", { description: err instanceof Error ? err.message : String(err) });
      });
  };

  const dialogProvider = dialog?.mode === "edit" ? (providers.find((p) => p.id === dialog.providerId) ?? null) : null;

  return (
    <div className="flex h-full flex-col gap-4 overflow-y-auto">
      <section className="flex flex-col gap-4">
        {/* 头部：说明 + 新增服务商（右上角） */}
        <div className="flex items-start justify-between gap-3">
          <div>
            <h2 className="font-medium">服务商与模型</h2>
            <p className="mt-1 text-muted-foreground text-xs">
              可配置多个服务商，每个服务商下可添加多个模型；对话默认使用勾选的默认模型，输入区可临时切换。点击卡片进入配置。
            </p>
          </div>
          <button
            className="inline-flex h-8 shrink-0 items-center rounded-lg bg-primary px-3 text-primary-foreground text-xs outline-none transition-colors hover:bg-primary/90 focus-visible:ring-2 focus-visible:ring-ring"
            onClick={() => setDialog({ mode: "create" })}
            type="button"
          >
            新增服务商
          </button>
        </div>

        {/* 卡片网格 */}
        {providers.length === 0 ? (
          <p className="rounded-lg border border-dashed px-3 py-10 text-center text-muted-foreground text-sm">
            还没有服务商，点右上角"新增服务商"开始配置。
          </p>
        ) : (
          <div className="grid gap-4 sm:grid-cols-2 xl:grid-cols-3">
            {providers.map((p) => (
              <ProviderCard
                key={p.id}
                models={models.filter((m) => m.providerId === p.id)}
                onConfigure={() => setDialog({ mode: "edit", providerId: p.id })}
                onDelete={() => handleDeleteProvider(p.id)}
                provider={p}
              />
            ))}
          </div>
        )}
      </section>

      <ProviderDialog
        mode={dialog?.mode ?? "create"}
        models={models}
        onClose={() => setDialog(null)}
        onChanged={() => {
          void reload().catch((err) => {
            toast.error("刷新列表失败", { description: err instanceof Error ? err.message : String(err) });
          });
        }}
        onSaved={(p) => {
          void reload()
            .then(() => {
              // 新增成功 → 转为编辑态继续配模型；编辑成功 → 定位到该服务商
              setDialog({ mode: "edit", providerId: p.id });
            })
            .catch((err) => {
              toast.error("刷新列表失败", { description: err instanceof Error ? err.message : String(err) });
            });
        }}
        open={dialog !== null}
        provider={dialogProvider}
      />
    </div>
  );
}

/** 设置模块定义（icon 为 Lucide 组件，渲染时转节点；未实现模块走占位面板） */
interface SettingsTabDef {
  value: string;
  label: string;
  icon: LucideIcon;
  placeholderDesc: string;
  /** 已实现模块的内容；缺省渲染占位面板 */
  content?: ReactNode;
}

const SETTINGS_TABS: SettingsTabDef[] = [
  { value: "providers", label: "服务商与模型", icon: Cpu, placeholderDesc: "", content: <ProvidersPanel /> },
  {
    value: "mcp",
    label: "MCP 连接器",
    icon: PlugZap,
    placeholderDesc: "接入与管理 MCP 服务器（工具动态注册进智能体循环），待实现。",
  },
  {
    value: "skills",
    label: "Skill 技能",
    icon: Blocks,
    placeholderDesc: "管理用户自定义 Skill 扩展（提示词与工作流技能包），待实现。",
  },
  {
    value: "usage",
    label: "用量统计",
    icon: BarChart3,
    placeholderDesc: "模型调用量与 token 消耗统计，待实现。",
  },
  {
    value: "profile",
    label: "个人中心",
    icon: UserRound,
    placeholderDesc: "本地用户资料与偏好设置，待实现。",
  },
];

/** 设置页：DripTabs 模块框架（进入时收起全局侧栏——左缘热区滑入抽屉仍可用，离开时恢复原值） */
export default function SettingsPage() {
  const setSidebarCollapsed = useSystemStore((s) => s.setSidebarCollapsed);
  useEffect(() => {
    const prev = useSystemStore.getState().sidebarCollapsed;
    setSidebarCollapsed(true);
    return () => setSidebarCollapsed(prev);
  }, [setSidebarCollapsed]);

  const items: DripTabItem[] = SETTINGS_TABS.map((tab) => {
    const Icon = tab.icon;
    return {
      value: tab.value,
      label: tab.label,
      icon: <Icon className="size-4" />,
      content: tab.content ?? <SettingsPlaceholder icon={tab.icon} title={tab.label} desc={tab.placeholderDesc} />,
    };
  });
  return <DripTabs aria-label="设置模块" className="h-full border-0 bg-transparent shadow-none" defaultValue="providers" items={items} />;
}

"use client";

// 会话输入区：基于 HextaUI prompt-input 组件骨架（src/components/prompt-input/），
// 业务功能（模型分组 / 项目归属 / 审批开关 / 语音）沿用原有实现接入。
import {
  BotIcon,
  ChevronDownIcon,
  FolderIcon,
  FolderPlusIcon,
  HandIcon,
  PaperclipIcon,
  type LucideIcon,
  MicIcon,
  ShieldCheckIcon,
} from "lucide-react";
import { motion, useReducedMotion } from "motion/react";
import { useEffect, useRef, useState } from "react";
import {
  Menu,
  MenuGroup,
  MenuGroupLabel,
  MenuItem,
  MenuPopup,
  MenuRadioGroup,
  MenuRadioItem,
  MenuTrigger,
} from "@/components/ui/menu";
import { cn } from "@/lib/utils";
import {
  PromptInput,
  PromptInputActions,
  PromptInputAttachments,
  PromptInputBody,
  PromptInputFooter,
  PromptInputInset,
  PromptInputSubmit,
  PromptInputTextarea,
  PromptInputTools,
  usePromptInput,
  type PromptMessage,
} from "@/components/prompt-input/prompt-input";

export interface PromptBarModel {
  id: string;
  name: string;
  hint?: string;
}

/** 模型分组（按服务商聚合，一组一个 MenuGroup） */
export interface PromptBarModelGroup {
  id: string;
  label: string;
  models: PromptBarModel[];
}

export interface PromptBarApp {
  id: string;
  name: string;
  icon: LucideIcon;
  tint?: string;
}

/** 项目选项（用于会话归属选择） */
export interface PromptBarProject {
  id: string;
  name: string;
  path?: string;
}

/** 任务场景选项（问数 / 看板 / 报表等，渲染为工具行内的模式选择控件） */
export interface PromptBarScene {
  value: string;
  label: string;
  icon?: LucideIcon;
  description?: string;
}

export interface PromptBarAttachment {
  id: string;
  name: string;
  kind: "file" | "image";
}

/** 审批级别：manual=手动审批 / auto=自动审批 / full=完全访问 */
export type ApprovalLevel = "manual" | "auto" | "full";

export interface PromptBarSendPayload {
  text: string;
  model: string;
  approval: ApprovalLevel;
  apps: string[];
  attachments: PromptBarAttachment[];
}

export interface PromptBarProps {
  placeholder?: string;
  /** 模型分组列表（按服务商聚合；空 = 菜单占位"模型"） */
  modelGroups?: PromptBarModelGroup[];
  /** 默认选中的模型 id（conf_model.id）；异步到达时同步选中态 */
  defaultModel?: string;
  /** 模型选中回调（页面级共享选中态，多个输入区实例间同步） */
  onModelChange?: (modelId: string) => void;
  apps?: PromptBarApp[];
  defaultApps?: string[];
  /** 项目列表：与 onCreateProject 任一非空即渲染"选项目"菜单 */
  projects?: PromptBarProject[];
  defaultProject?: string;
  onProjectChange?: (projectId: string) => void;
  /** "创建项目"选项回调（点击弹出文件夹选择器等，由调用方实现） */
  onCreateProject?: () => void;
  /** 任务场景列表（空 = 不渲染场景选择控件） */
  scenes?: PromptBarScene[];
  /** 默认选中的场景 value（页面级共享选中态） */
  defaultScene?: string;
  /** 场景选中回调 */
  onSceneChange?: (scene: string) => void;
  /** 默认审批级别（manual=手动审批 / auto=自动审批 / full=完全访问） */
  defaultApproval?: ApprovalLevel;
  transcript?: string;
  onSend?: (payload: PromptBarSendPayload) => void;
  className?: string;
}

const defaultModelGroups: PromptBarModelGroup[] = [];

const defaultApps: PromptBarApp[] = [];

const easeOut = [0.23, 1, 0.32, 1] as const;
const press = "transition-[color,background-color,border-color,scale] duration-150 ease-out active:scale-[0.97]";
const menuMotion =
  "transition-[scale,opacity] duration-150 ease-out data-ending-style:scale-95 data-starting-style:scale-95 data-ending-style:opacity-0 data-starting-style:opacity-0";
const toolBtn = cn(
  "inline-flex h-8 shrink-0 items-center gap-1.5 rounded-full px-2.5 text-muted-foreground text-xs outline-none hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring data-popup-open:bg-accent data-popup-open:text-foreground",
  press,
);

export function PromptBar({
  placeholder = "Ask anything or attach a file…",
  modelGroups = defaultModelGroups,
  defaultModel,
  onModelChange,
  apps = defaultApps,
  defaultApps: initialApps = [],
  projects = [],
  defaultProject,
  onProjectChange,
  onCreateProject,
  scenes = [],
  defaultScene,
  onSceneChange,
  defaultApproval = "manual",
  transcript = "Find a 30 minute slot with Priya next week and draft the invite.",
  onSend,
  className,
}: PromptBarProps) {
  const reduce = useReducedMotion();
  const [model, setModel] = useState(defaultModel ?? "");
  const [project, setProject] = useState(defaultProject ?? projects[0]?.id ?? "");
  const selectedProject = projects.find((p) => p.id === project);
  // defaultProject 变化时同步选中态（如"创建项目"后自动选中新项目）
  useEffect(() => {
    if (defaultProject !== undefined) setProject(defaultProject);
  }, [defaultProject]);
  // defaultModel 变化时同步选中态（页面级选中态为唯一事实源，含配置异步加载与跨实例切换）
  useEffect(() => {
    if (defaultModel !== undefined) setModel(defaultModel);
  }, [defaultModel]);
  const [approval, setApproval] = useState<ApprovalLevel>(defaultApproval);
  const [active, setActive] = useState<string[]>(initialApps);
  const [recording, setRecording] = useState(false);
  const [scene, setScene] = useState(defaultScene ?? scenes[0]?.value ?? "");
  // defaultScene 变化时同步选中态（页面级选中态为唯一事实源）
  useEffect(() => {
    if (defaultScene !== undefined) setScene(defaultScene);
  }, [defaultScene]);

  const hasFooter = projects.length > 0 || onCreateProject;
  const current = modelGroups.flatMap((g) => g.models).find((m) => m.id === model);

  const handleSend = (message: PromptMessage) => {
    onSend?.({
      text: message.text,
      model,
      approval,
      apps: active,
      attachments: message.files.map((f) => ({
        id: f.id,
        name: f.name,
        kind: f.type.startsWith("image/") ? "image" : "file",
      })),
    });
  };

  return (
    <div className={cn("w-full", className)}>
      <PromptInput
        disabled={recording}
        onSubmit={handleSend}
        maxFiles={10}
        layout="expanded"
        globalDrop
      >
        {/* 无 meta 行时去掉外层灰底，仅保留输入体 */}
        <PromptInputInset bare={!hasFooter}>
          <PromptInputBody data-dictating={recording ? "" : undefined}>
            <PromptInputAttachments />

            <PromptInputTools>
              <PlusButton />
              <PillSelect
                label="任务场景"
                options={scenes}
                value={scene}
                onChange={(v) => {
                  setScene(v);
                  onSceneChange?.(v);
                }}
              />
              <PillSelect
                label="审批"
                options={APPROVAL_OPTIONS}
                value={approval}
                onChange={(v) => setApproval(v as ApprovalLevel)}
              />
            </PromptInputTools>

            <PromptInputTextarea
              placeholder={recording ? "Listening…" : placeholder}
              className="min-h-16"
              onKeyDown={(e) => {
                // 录音期间禁止发送
                if (recording && e.key === "Enter") e.preventDefault();
              }}
            />

            <PromptInputActions>
              <Menu>
                <MenuTrigger className={toolBtn}>
                  <span className="font-medium">{current?.name ?? "模型"}</span>
                  <ChevronDownIcon className="size-3.5 transition-[rotate] duration-200 ease-out in-data-popup-open:rotate-180" />
                </MenuTrigger>
                <MenuPopup align="end" className={cn("min-w-52", menuMotion)} side="top" sideOffset={8}>
                  {modelGroups.length === 0 ? (
                    <MenuGroup>
                      <MenuGroupLabel>模型</MenuGroupLabel>
                      <MenuItem disabled>尚未配置模型</MenuItem>
                    </MenuGroup>
                  ) : (
                    modelGroups.map((group) => (
                      <MenuGroup key={group.id}>
                        <MenuGroupLabel>{group.label}</MenuGroupLabel>
                        <MenuRadioGroup
                          onValueChange={(v) => {
                            setModel(String(v));
                            onModelChange?.(String(v));
                          }}
                          value={model}
                        >
                          {group.models.map((m) => (
                            <MenuRadioItem key={m.id} value={m.id}>
                              <span className="flex w-full items-center justify-between gap-4">
                                {m.name}
                                {m.hint && <span className="text-muted-foreground text-xs">{m.hint}</span>}
                              </span>
                            </MenuRadioItem>
                          ))}
                        </MenuRadioGroup>
                      </MenuGroup>
                    ))
                  )}
                </MenuPopup>
              </Menu>
              <VoiceButton
                recording={recording}
                setRecording={setRecording}
                transcript={transcript}
              />
              <PromptInputSubmit />
            </PromptInputActions>
          </PromptInputBody>

          {/* 底部 meta 行：会话归属项目选择 */}
          {(projects.length > 0 || onCreateProject) && (
            <PromptInputFooter>
              <Menu>
                <MenuTrigger className={toolBtn}>
                  <FolderIcon className="size-3.5" />
                  <span className="font-medium">{selectedProject?.name ?? "选择项目"}</span>
                  <ChevronDownIcon className="size-3.5 transition-[rotate] duration-200 ease-out in-data-popup-open:rotate-180" />
                </MenuTrigger>
                <MenuPopup align="start" className={cn("min-w-56", menuMotion)} side="top" sideOffset={8}>
                  {projects.length > 0 && (
                    <MenuGroup>
                      <MenuGroupLabel>项目</MenuGroupLabel>
                      <MenuRadioGroup
                        onValueChange={(v) => {
                          setProject(String(v));
                          onProjectChange?.(String(v));
                        }}
                        value={project}
                      >
                        {projects.map((p) => (
                          <MenuRadioItem key={p.id} value={p.id}>
                            <span className="flex w-full items-center justify-between gap-4">
                              {p.name}
                              {p.path && (
                                <span className="truncate text-muted-foreground text-xs">{p.path}</span>
                              )}
                            </span>
                          </MenuRadioItem>
                        ))}
                      </MenuRadioGroup>
                    </MenuGroup>
                  )}
                  {onCreateProject && (
                    <MenuItem onClick={() => onCreateProject()}>
                      <FolderPlusIcon />
                      创建项目
                    </MenuItem>
                  )}
                </MenuPopup>
              </Menu>
            </PromptInputFooter>
          )}
        </PromptInputInset>
      </PromptInput>

      {apps.length > 0 && (
        <div className="-mx-1 mt-2 flex items-center gap-1 overflow-x-auto px-2 py-0.5 [mask-image:linear-gradient(to_right,black_calc(100%-24px),transparent)] [scrollbar-width:none]">
          <span className="me-1 shrink-0 text-muted-foreground text-xs">Connected</span>
          {apps.map((app) => {
            const on = active.includes(app.id);
            const Icon = app.icon;
            return (
              <button
                aria-pressed={on}
                className={cn(
                  "inline-flex h-7 shrink-0 items-center gap-1.5 rounded-full border px-2 text-xs outline-none focus-visible:ring-2 focus-visible:ring-ring",
                  press,
                  on
                    ? "bg-card text-foreground"
                    : "border-dashed border-border text-muted-foreground hover:border-solid hover:text-foreground",
                )}
                key={app.id}
                onClick={() => setActive((list) => (on ? list.filter((x) => x !== app.id) : [...list, app.id]))}
                type="button"
              >
                <Icon className={cn("size-3.5 transition-colors duration-150", on && app.tint)} />
                {app.name}
                <motion.span
                  animate={{ opacity: on ? 1 : 0, scale: on ? 1 : 0.5, width: on ? 6 : 0, marginInlineStart: on ? 0 : -6 }}
                  className="h-1.5 shrink-0 rounded-full bg-success"
                  initial={false}
                  transition={{ duration: reduce ? 0 : 0.2, ease: easeOut }}
                />
              </button>
            );
          })}
        </div>
      )}
    </div>
  );
}

/** 工具行内通用选择控件：ghost pill 触发 + 图标/描述/选中勾单选菜单（对应官方 PromptInputSelect） */
function PillSelect({
  label,
  options,
  value,
  onChange,
}: {
  label: string;
  options: PromptBarScene[];
  value: string;
  onChange: (value: string) => void;
}) {
  if (options.length === 0) return null;
  const current = options.find((s) => s.value === value);
  const CurrentIcon = current?.icon;
  return (
    <Menu>
      <MenuTrigger aria-label={label} className={toolBtn}>
        {CurrentIcon && <CurrentIcon className="size-3.5" />}
        <span className="font-medium">{current?.label ?? label}</span>
        <ChevronDownIcon className="size-3.5 transition-[rotate] duration-200 ease-out in-data-popup-open:rotate-180" />
      </MenuTrigger>
      <MenuPopup align="start" className={cn("min-w-56", menuMotion)} side="top" sideOffset={8}>
        <MenuGroup>
          <MenuGroupLabel>{label}</MenuGroupLabel>
          <MenuRadioGroup
            onValueChange={(v) => onChange(String(v))}
            value={value}
          >
            {options.map((s) => {
              const Icon = s.icon;
              return (
                <MenuRadioItem key={s.value} value={s.value}>
                  <span className="flex w-full min-w-0 items-start gap-2 py-0.5">
                    {Icon && <Icon className="mt-0.5 size-4 shrink-0" />}
                    <span className="flex min-w-0 flex-col">
                      <span>{s.label}</span>
                      {s.description && (
                        <span className="truncate text-muted-foreground text-xs">
                          {s.description}
                        </span>
                      )}
                    </span>
                  </span>
                </MenuRadioItem>
              );
            })}
          </MenuRadioGroup>
        </MenuGroup>
      </MenuPopup>
    </Menu>
  );
}

/** 加号按钮：打开系统文件选择器（真实附件） */
function PlusButton() {
  const context = usePromptInput();
  return (
    <button
      aria-label="Attach"
      className="grid size-8 shrink-0 place-items-center rounded-full text-muted-foreground outline-none hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
      onClick={() => context.openFileDialog()}
      type="button"
    >
      <PaperclipIcon className="size-4" />
    </button>
  );
}

/** 审批级别选项（形态对齐豆包：手动审批 / 自动审批 / 完全访问） */
const APPROVAL_OPTIONS: PromptBarScene[] = [
  { value: "manual", label: "手动审批", icon: HandIcon, description: "重要操作由你确认" },
  { value: "auto", label: "自动审批", icon: BotIcon, description: "由 AI 审核，必要时再询问你" },
  { value: "full", label: "完全访问", icon: ShieldCheckIcon, description: "不经审批，直接在本机运行" },
];

/** 语音按钮（占位演示）：录音态展示电平动画，结束后把模拟转写文本回填输入框 */
function VoiceButton({
  recording,
  setRecording,
  transcript,
}: {
  recording: boolean;
  setRecording: (v: boolean) => void;
  transcript: string;
}) {
  const reduce = useReducedMotion();
  const { text, setText, textareaRef } = usePromptInput();
  const [levels, setLevels] = useState([0.3, 0.5, 0.8, 0.5, 0.3]);
  const [seconds, setSeconds] = useState(0);

  const stop = (keep: boolean) => {
    setRecording(false);
    if (keep) {
      setText(text ? `${text.trimEnd()} ${transcript}` : transcript);
      requestAnimationFrame(() => textareaRef.current?.focus());
    }
  };
  const stopRef = useRef(stop);
  stopRef.current = stop;

  useEffect(() => {
    if (!recording) return;
    setSeconds(0);
    const start = Date.now();
    const level = setInterval(() => {
      if (!reduce) {
        const t = Date.now() / 160;
        setLevels((prev) =>
          prev.map((_, i) => {
            const shape = 1 - Math.abs(i - 2) * 0.22;
            const wave = 0.45 + 0.35 * Math.sin(t + i * 0.9) * Math.sin(t / 3.1);
            return Math.max(0.3, Math.min(1, (wave + Math.random() * 0.35) * shape));
          }),
        );
      }
      setSeconds(Math.floor((Date.now() - start) / 1000));
    }, 110);
    const auto = setTimeout(() => stopRef.current(true), 4200);
    return () => {
      clearInterval(level);
      clearTimeout(auto);
    };
  }, [recording, reduce]);

  return (
    <motion.button
      animate={{ width: recording ? "auto" : 32 }}
      aria-label={recording ? "Stop recording" : "Dictate"}
      aria-pressed={recording}
      className={cn(
        "inline-flex h-8 shrink-0 items-center overflow-hidden rounded-full outline-none transition-colors duration-150 focus-visible:ring-2 focus-visible:ring-ring",
        recording
          ? "bg-destructive/10 text-destructive-foreground"
          : "text-muted-foreground hover:bg-accent hover:text-foreground",
      )}
      initial={false}
      onClick={() => (recording ? stop(true) : setRecording(true))}
      transition={{ duration: reduce ? 0 : 0.25, ease: easeOut }}
      type="button"
      whileTap={{ scale: 0.97 }}
    >
      {recording ? (
        <span className="flex items-center gap-2 px-2.5">
          <motion.span
            animate={{ opacity: [1, 0.45, 1] }}
            className="size-2 shrink-0 rounded-full bg-destructive"
            transition={{ duration: 1.1, ease: "easeInOut", repeat: Number.POSITIVE_INFINITY }}
          />
          <span aria-hidden className="flex h-4 items-center gap-[3px]">
            {levels.map((l, i) => (
              <motion.span
                animate={{ scaleY: l }}
                className="h-4 w-[3px] origin-center rounded-full bg-current"
                key={i}
                transition={{ type: "spring", stiffness: 700, damping: 30 }}
              />
            ))}
          </span>
          <span className="font-mono text-xs tabular-nums">0:{String(seconds).padStart(2, "0")}</span>
        </span>
      ) : (
        <span className="grid size-8 shrink-0 place-items-center">
          <MicIcon className="size-4" />
        </span>
      )}
    </motion.button>
  );
}

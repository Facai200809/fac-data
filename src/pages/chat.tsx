/**
 * 对话页：main 区展示当前 conversation 的历史 message + AI 输入框。
 * 输入框复用 devl prompt-bar（https://devl.dev/components/prompt-bar）。
 * 数据来自 chat store（IPC 持久化，经 lib 归口），会话列表在侧栏 ConversationTree 中选择。
 * ADR-008 运行态：按轮次渲染（流式 turns 与历史 buildHistoryTurns 同构）——
 * assistant 正文气泡 + reasoning 思维链行（m0004 落库，历史可回放）+ 工具 tag；
 * reasoning / 工具行统一"图标 + 标题 + 单行裁剪"形态（思考紫 / 工具蓝·绿淡染，无线框），
 * 点击展开 max-height 详情（滚轮查看），无下拉按钮。
 */
import { memo, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { toast } from "@yusufceng1z/ding-react";
import { Streamdown } from "streamdown";
import { createCjkPlugin } from "@streamdown/cjk";
import {
  BarChart3Icon,
  BrainIcon,
  DatabaseIcon,
  EyeIcon,
  FilePenIcon,
  FileSearchIcon,
  FileTextIcon,
  FlaskConicalIcon,
  LayoutDashboardIcon,
  Loader2Icon,
  MessageCircleIcon,
  SaveIcon,
  SearchIcon,
  SigmaIcon,
  Table2Icon,
  TableIcon,
  WrenchIcon,
  CodeXmlIcon,
} from "lucide-react";
import { PromptBar, type PromptBarModelGroup } from "@/components/prompt-bar";
import { ArtifactSheet } from "@/components/artifact-preview/artifact-sheet";
import { buildHistoryTurns, useChatStore } from "@/stores/chat";
import { listModels, listProviders } from "@/lib/agent";
import { pickFolder } from "@/lib/dialog";
import { cn } from "@/lib/utils";
import type { ToolCallInfo } from "@/types/agent";
import type { Scene } from "@/types/agent";

/** 行配色（采纳 fac-ai-panel 同款 Semi 色板：0 号色阶淡染背景 + 6 号色阶文字/图标
    + 左侧 4px 同色竖条；dark 模式保持同色相、背景降饱和柔化避免刺眼；圆角沿用本项目 rounded-lg）：
    思考=indigo / 工具运行中=violet / 工具完成=green */
const ROW_VARIANTS = {
  reasoning:
    "bg-[rgb(236,239,248)] text-[rgb(51,66,161)] border-l-4 border-l-[rgb(51,66,161)] " +
    "dark:bg-[rgb(30,34,70)] dark:text-[rgb(139,152,218)] dark:border-l-[rgb(139,152,218)]",
  toolRunning:
    "bg-[rgb(243,237,249)] text-[rgb(87,47,179)] border-l-4 border-l-[rgb(87,47,179)] " +
    "dark:bg-[rgb(46,36,76)] dark:text-[rgb(172,151,226)] dark:border-l-[rgb(172,151,226)]",
  toolDone:
    "bg-[rgb(236,247,236)] text-[rgb(48,149,59)] border-l-4 border-l-[rgb(48,149,59)] " +
    "dark:bg-[rgb(26,46,30)] dark:text-[rgb(136,212,141)] dark:border-l-[rgb(136,212,141)]",
} as const;

/** 统一 tag 行：图标 + 标题 + 单行内容（裁剪省略；流式时内容自动滚动跟随）；
    点击 tag 向下展开定高详情（超出部分滚轮查看），无下拉按钮与提示文案 */
function TagRow({
  icon,
  title,
  inline,
  detail,
  followStream,
  variant,
  mode,
  inlineExtra,
}: {
  /** 行首图标（运行态由调用方换为 spinner） */
  icon: ReactNode;
  title: string;
  /** 单行内容（纯文本；流式时传入最新全文，行内自动滚动到最右） */
  inline: string;
  /** 点击展开的详情节点（渲染在定高滚动容器内） */
  detail?: ReactNode;
  /** 流式跟随：inline 变化时自动滚到行尾 */
  followStream?: boolean;
  /** 行配色变体 */
  variant: keyof typeof ROW_VARIANTS;
  /** 是否在标题与内容之间添加分隔线 */
  mode: "reasoning" | "tool";
  /** 行尾附加节点（产物链接 chip 等可交互元素；由调用方自行 stopPropagation） */
  inlineExtra?: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const inlineRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (followStream && inlineRef.current) {
      inlineRef.current.scrollLeft = inlineRef.current.scrollWidth;
    }
  }, [inline, followStream]);
  return (
    <div className="w-full min-w-0">
      <button
        aria-expanded={open}
        className={cn(
          "flex w-full min-w-0 cursor-pointer items-center gap-2 rounded px-2.5 py-1.5 text-xs outline-none transition-colors focus-visible:ring-2 focus-visible:ring-ring",
          ROW_VARIANTS[variant],
        )}
        onClick={() => setOpen((v) => !v)}
        type="button"
      >
        {/* 图标统一放进 16px 盒（与 text-xs 行高一致）再居中，避免图标与文字光学错位 */}
        <span aria-hidden className="flex size-4 shrink-0 items-center justify-center">
          {icon}
        </span>
        <span className="mt-0.5 shrink-0 font-medium leading-4">{title}</span>
        <span className="mt-0.5">{mode === "reasoning" ? "·" : "|"}</span>
        <div
          aria-hidden
          className="min-w-0 flex-1 overflow-hidden text-left whitespace-nowrap opacity-80"
          ref={inlineRef}
        >
          <span className="mt-0.5 inline-block whitespace-nowrap leading-4">{inline}</span>
        </div>
        {inlineExtra}
      </button>
      {/* 详情：max-height 容器（短内容按实际高度收缩），超出部分鼠标滚轮查看 */}
      {open && detail && (
        <div className="mt-1 flex max-h-48 w-full min-w-0 flex-col gap-1 overflow-y-auto rounded-lg bg-muted/40 p-2 text-xs">
          {detail}
        </div>
      )}
    </div>
  );
}

/** 工具名 → 中文别名 + 图标（lucide）；未收录的工具名回退为原名 + 扳手 */
const TOOL_META: Record<string, { icon: typeof DatabaseIcon; alias: string }> = {
  list_datasources: { icon: DatabaseIcon, alias: "查数据源" },
  inspect_schema: { icon: TableIcon, alias: "看表结构" },
  preview_data: { icon: EyeIcon, alias: "预览数据" },
  query_data: { icon: SearchIcon, alias: "查数据" },
  describe_stats: { icon: SigmaIcon, alias: "描述统计" },
  gen_chart_config: { icon: BarChart3Icon, alias: "出图表" },
  save_artifact: { icon: SaveIcon, alias: "存产物" },
  // ack 组（文件与沙箱）
  read_file: { icon: FileSearchIcon, alias: "读文件" },
  write_file: { icon: FilePenIcon, alias: "写文件" },
  run_js: { icon: CodeXmlIcon, alias: "跑 JS" },
  run_python: { icon: FlaskConicalIcon, alias: "跑 Python" },
};

/** 从入参 JSON 提取 comment（registry 协议注入的调用理由；缺省/非串/空串返回 undefined） */
const argsComment = (args: unknown): string | undefined => {
  if (args && typeof args === "object" && !Array.isArray(args)) {
    const c = (args as Record<string, unknown>)["comment"];
    return typeof c === "string" && c.trim() ? c.trim() : undefined;
  }
  return undefined;
};

/** 会产出产物的工具（落盘 .fac/outputs/，args 含 filename） */
const ARTIFACT_TOOLS = new Set(["save_artifact", "write_file"]);

/** 合法产物类型（与后端 VALID_KINDS 对齐；write_file 固定 data） */
const ARTIFACT_KINDS: Record<string, { icon: typeof FileTextIcon; label: string }> = {
  report: { icon: FileTextIcon, label: "报告" },
  dashboard: { icon: LayoutDashboardIcon, label: "看板" },
  chart: { icon: BarChart3Icon, label: "图表" },
  data: { icon: Table2Icon, label: "数据" },
};

/** 从工具调用入参提取产物目标：产产物工具且 filename 为非空串才返回（kind 非法回退 data） */
const artifactFromArgs = (call: ToolCallInfo): { filename: string; kind: string } | null => {
  if (!ARTIFACT_TOOLS.has(call.name) || !call.args || typeof call.args !== "object") return null;
  const filename = (call.args as Record<string, unknown>)["filename"];
  if (typeof filename !== "string" || !filename.trim()) return null;
  const rawKind = (call.args as Record<string, unknown>)["kind"];
  const kind = typeof rawKind === "string" && rawKind in ARTIFACT_KINDS ? rawKind : "data";
  return { filename, kind };
};

/** 产物链接 chip：行尾轻量入口，点击打开右侧产物预览抽屉。
    TagRow 整行是 button（HTML 禁止嵌套 button），故用 span role=button + stopPropagation；
    运行中灰置不可点（文件可能尚未落盘），完成/历史可点 */
function ArtifactChip({ filename, kind, running }: { filename: string; kind: string; running?: boolean }) {
  const openArtifact = useChatStore((s) => s.openArtifact);
  const { icon: KindIcon, label } = ARTIFACT_KINDS[kind] ?? ARTIFACT_KINDS.data;
  if (running) {
    return (
      <span
        className="inline-flex shrink-0 items-center gap-1 rounded bg-foreground/10 px-1.5 py-0.5 opacity-50"
        title="产物落盘中…"
      >
        <KindIcon className="size-3" />
        <span className="max-w-48 truncate">{filename}</span>
      </span>
    );
  }
  return (
    <span
      className="inline-flex shrink-0 cursor-pointer items-center gap-1 rounded bg-foreground/10 px-1.5 py-0.5 outline-none transition-colors hover:underline focus-visible:ring-2 focus-visible:ring-ring"
      onClick={(e) => {
        e.stopPropagation();
        openArtifact({ filename, kind });
      }}
      onKeyDown={(e) => {
        if (e.key !== "Enter" && e.key !== " ") return;
        e.stopPropagation();
        openArtifact({ filename, kind });
      }}
      role="button"
      tabIndex={0}
      title={`预览产物 ${filename}（${label}）`}
    >
      <KindIcon className="size-3" />
      <span className="max-w-48 truncate">{filename}</span>
    </span>
  );
}

/** 工具调用行：别名 + 单行内容（模型写的调用理由 comment 优先，缺省回退观察摘要）；运行中蓝色 spinner，
    完成绿色工具图标；点击展开入参 JSON 与观察全文；产产物工具附行尾产物链接 chip */
function ToolTag({ call, running, summary, output }: { call: ToolCallInfo; running?: boolean; summary?: string; output?: string }) {
  const meta = TOOL_META[call.name] ?? { icon: WrenchIcon, alias: call.name };
  const icon = running ? (
    <Loader2Icon className="size-3.5 shrink-0 animate-spin" />
  ) : (
    <meta.icon className="size-3.5 shrink-0" />
  );
  const artifact = artifactFromArgs(call);
  return (
    <TagRow
      mode="tool"
      detail={
        <>
          <pre className="shrink-0 whitespace-pre-wrap text-muted-foreground [overflow-wrap:anywhere]">
            {JSON.stringify(call.args, null, 2)}
          </pre>
          {(output ?? summary) && (
            <pre className="whitespace-pre-wrap [overflow-wrap:anywhere]">{output ?? summary}</pre>
          )}
        </>
      }
      followStream={running}
      icon={icon}
      inline={running ? "调用中…" : (argsComment(call.args) ?? summary ?? "")}
      inlineExtra={artifact && <ArtifactChip filename={artifact.filename} kind={artifact.kind} running={running} />}
      title={meta.alias}
      variant={running ? "toolRunning" : "toolDone"}
    />
  );
}

/** reasoning 思维链行（紫）：运行态流式跟随 + 历史（m0004 落库回读）渲染；详情用 markdown 渲染 */
function ReasoningRow({ text, streaming }: { text: string; streaming?: boolean }) {
  return (
    <TagRow
      mode="reasoning"
      detail={<Markdown streaming={streaming} text={text} />}
      followStream={streaming}
      icon={
        <BrainIcon className={cn("size-3.5 shrink-0", streaming && "animate-pulse")} />
      }
      inline={text}
      title="思考"
      variant="reasoning"
    />
  );
}

/** markdown 渲染（streamdown，AI 流式场景标准件）：流式时解析未闭合语法块并逐词 blurIn 淡入
    （CJK 插件让中文按字动画），静态内容关闭动画直接渲染 */
const cjkPlugin = createCjkPlugin();
function Markdown({ text, streaming }: { text: string; streaming?: boolean }) {
  return (
    <Streamdown
      animated={streaming ? { animation: "blurIn" } : false}
      parseIncompleteMarkdown={streaming}
      plugins={{ cjk: cjkPlugin }}
    >
      {text}
    </Streamdown>
  );
}

/** 统一轮次视图（user 气泡 / assistant reasoning + 正文 + 工具 tags），流式与历史共用。
    memo 化：流式增量只重渲染当前轮，历史轮与已封口轮的 props 稳定即跳过 */
const TurnView = memo(function TurnView({
  role,
  content,
  createdAt,
  reasoning,
  tools = [],
  streaming,
}: {
  role: "user" | "assistant";
  content: string;
  createdAt?: string;
  reasoning?: string;
  tools?: { call: ToolCallInfo; running?: boolean; summary?: string; output?: string }[];
  /** 运行态当前轮：reasoning 与正文带流式光标 */
  streaming?: boolean;
}) {
  if (role === "user") {
    return (
      <div className="flex w-full flex-col gap-1">
        <div className="flex w-full flex-col items-end">
          <div className="max-w-[80%] rounded-2xl rounded-br-sm bg-primary px-3.5 py-2 text-primary-foreground text-sm leading-6 whitespace-pre-wrap [overflow-wrap:anywhere]">
            {content}
          </div>
        </div>
        {createdAt && <span className="px-1 text-muted-foreground text-xs tabular-nums">{createdAt}</span>}
      </div>
    );
  }
  return (
    <div className="flex w-full min-w-0 flex-col items-start gap-1.5">
      {reasoning && <ReasoningRow streaming={streaming} text={reasoning} />}
      {content && (
        <div className="max-w-[80%] rounded-2xl rounded-bl-sm bg-muted px-3.5 py-2 text-foreground text-sm leading-6 [&_pre]:max-w-full [&_pre]:overflow-x-auto">
          <Markdown streaming={streaming} text={content} />
        </div>
      )}
      {tools.map((t) => (
        <ToolTag key={t.call.id} output={t.output} running={t.running} summary={t.summary} call={t.call} />
      ))}
      {createdAt && <span className="px-1 text-muted-foreground text-xs tabular-nums">{createdAt}</span>}
    </div>
  );
});

/** 场景三态（问数 / 看板 / 报表）：输入框内模式选择控件（PromptBar scenes），非会话属性 */
const SCENE_OPTIONS: {
  value: Scene;
  label: string;
  icon: typeof FileTextIcon;
  description: string;
}[] = [
  { value: "ask", label: "问数", icon: MessageCircleIcon, description: "对话式提问，直接分析数据" },
  { value: "dashboard", label: "看板", icon: LayoutDashboardIcon, description: "生成可视化图表看板" },
  { value: "report", label: "报表", icon: FileTextIcon, description: "生成结构化数据报表" },
];

export default function ChatPage() {
  const projects = useChatStore((s) => s.projects);
  const conversations = useChatStore((s) => s.conversations);
  const messages = useChatStore((s) => s.messages);
  const activeConversationId = useChatStore((s) => s.activeConversationId);
  const error = useChatStore((s) => s.error);
  const clearError = useChatStore((s) => s.clearError);
  const sendMessage = useChatStore((s) => s.sendMessage);
  const addConversation = useChatStore((s) => s.addConversation);
  const addProject = useChatStore((s) => s.addProject);
  const activeScene = useChatStore((s) => s.activeScene);
  const setScene = useChatStore((s) => s.setScene);
  const runs = useChatStore((s) => s.runs);
  const cancelRun = useChatStore((s) => s.cancelRun);

  // IPC 错误 → ding toast（标题短句 + description 放完整信息；错误常驻可手动关闭）
  useEffect(() => {
    if (error) {
      toast.error("操作失败", { description: error });
      clearError();
    }
  }, [error, clearError]);

  // 空态下 PromptBar 的目标项目（新会话归属）
  const [newProjectId, setNewProjectId] = useState<string | null>(projects[0]?.id ?? null);

  // 模型配置（prompt bar 选择控件数据源：按服务商分组；默认选中 is_default 模型）
  const [modelGroups, setModelGroups] = useState<PromptBarModelGroup[]>([]);
  const [backendDefaultModelId, setBackendDefaultModelId] = useState<string | null>(null);
  const [selectedModelId, setSelectedModelId] = useState<string | null>(null);
  useEffect(() => {
    void Promise.all([listProviders(), listModels()])
      .then(([ps, ms]) => {
        setModelGroups(
          ps.map((p) => ({
            id: p.id,
            label: p.name,
            models: ms
              .filter((m) => m.providerId === p.id)
              .map((m) => ({ id: m.id, name: m.modelName })),
          })),
        );
        setBackendDefaultModelId(ms.find((m) => m.isDefault)?.id ?? null);
      })
      .catch((err) => console.error("加载模型配置失败", err));
  }, []);
  // 有效选中：页面级手动选择 > 后端默认模型 > 未选中（后端兜底出厂默认）
  const effectiveModelId = selectedModelId ?? backendDefaultModelId ?? undefined;

  const conversation = conversations.find((c) => c.id === activeConversationId) ?? null;
  const project = projects.find((p) => p.id === conversation?.projectId) ?? null;
  const list = conversation ? (messages[conversation.id] ?? []) : [];
  const run = conversation ? runs[conversation.id] : undefined;
  const running = run?.running ?? false;

  // 历史轮次视图（消息列表 → 轮次）与运行态轮次统一渲染
  const historyTurns = useMemo(() => buildHistoryTurns(list), [list]);
  const runTurns = run?.turns ?? [];
  const lastRunTurn = runTurns[runTurns.length - 1];

  // 新轮次/流式增量到达时滚动到底部（依赖全部取原始值：数组身份每次渲染都会变，不能做依赖）
  const bottomRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    bottomRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [
    list.length,
    runTurns.length,
    lastRunTurn?.text.length,
    lastRunTurn?.reasoning.length,
    lastRunTurn?.toolCalls.length,
  ]);

  // 新建项目：选择文件夹 → IPC 落库（重复路径等错误已在 store 记录，此处仅中止流程）
  const handleCreateProject = () => {
    void pickFolder("选择项目文件夹").then(async (path) => {
      if (!path) return;
      const name = path.split("/").filter(Boolean).pop() ?? path;
      try {
        const id = await addProject({ name, path });
        setNewProjectId(id);
      } catch {
        // 错误已由 store 记录并展示
      }
    });
  };

  // 错误提示已由 ding toast 全局呈现（见上方 effect），页面内不再放横幅

  if (!conversation) {
    // 空态：PromptBar 居中；发送时在选中项目下新建会话并写入消息
    return (
      <div className="flex h-full items-center justify-center">
        <div className="flex w-full max-w-6xl flex-col gap-3">
          <PromptBar
            placeholder="向数据分析助手提问…"
            apps={[]}
            scenes={SCENE_OPTIONS}
            defaultScene={activeScene}
            onSceneChange={(s) => setScene(s as Scene)}
            modelGroups={modelGroups}
            defaultModel={effectiveModelId}
            onModelChange={setSelectedModelId}
            projects={projects}
            defaultProject={newProjectId ?? undefined}
            onProjectChange={setNewProjectId}
            onCreateProject={handleCreateProject}
            onSend={({ text, model }) => {
              const projectId = newProjectId ?? projects[0]?.id;
              if (!projectId) return;
              // 新建会话成功后再发送（此时 activeConversationId 已是服务端 id）
              void addConversation(projectId)
                .then(() => sendMessage(text, model))
                .catch(() => {
                  // 错误已由 store 记录并展示
                });
            }}
          />
        </div>
        {/* 产物预览抽屉（全局唯一实例；空态也可残留打开态，保持显隐一致） */}
        <ArtifactSheet />
      </div>
    );
  }

  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      {/* 会话头：标题 + 所属项目（本地文件夹） */}
      <div className="flex shrink-0 items-baseline gap-2 border-b pb-3">
        <h1 className="font-medium text-base">{conversation.title}</h1>
        {project && (
          <span className="truncate text-muted-foreground text-xs" title={project.path}>
            {project.name} · {project.path}
          </span>
        )}
      </div>

      {/* 轮次视图：历史 turns + 运行态 turns（流式与历史同构）；
          overflow-x-hidden 兜底防止长串撑出横向滚动 */}
      <div className="min-h-0 flex-1 overflow-x-hidden overflow-y-auto">
        <div className="mx-auto flex max-w-6xl flex-col gap-4 py-2">
          {historyTurns.map((t) => (
            <TurnView
              content={t.content}
              createdAt={t.createdAt}
              key={t.id}
              reasoning={t.reasoning}
              role={t.role}
              tools={t.toolCalls}
            />
          ))}
          {runTurns.map((t, i) => (
            <TurnView
              content={t.text}
              key={`run-${i}`}
              reasoning={t.reasoning}
              role="assistant"
              streaming={running && i === runTurns.length - 1}
              tools={t.toolCalls}
            />
          ))}
          <div ref={bottomRef} />
        </div>
      </div>

      {/* AI 输入框（devl prompt-bar）：与消息区同为 max-w-6xl，水平居中。
          运行中时场景切换禁用，发送按钮切换为"停止"（取消信号式，终态以 loopFinished 为准）。 */}
      <div className="mx-auto w-full max-w-6xl pb-1">
        <div className="mb-2 flex items-center justify-between">
          {running && (
            <button
              className="inline-flex items-center gap-1.5 rounded-full border border-destructive/40 px-3 py-1 text-destructive text-xs outline-none transition-colors hover:bg-destructive/10 focus-visible:ring-2 focus-visible:ring-ring"
              onClick={() => cancelRun(conversation.id)}
              type="button"
            >
              <span aria-hidden className="size-2 rounded-full bg-destructive" />
              停止
            </button>
          )}
        </div>
        <PromptBar
          placeholder={running ? "任务进行中…（可点上方停止）" : "向数据分析助手提问…"}
          apps={[]}
          scenes={SCENE_OPTIONS}
          defaultScene={activeScene}
          onSceneChange={(s) => setScene(s as Scene)}
          modelGroups={modelGroups}
          defaultModel={effectiveModelId}
          onModelChange={setSelectedModelId}
          onSend={({ text, model }) => {
            if (running) return;
            sendMessage(text, model);
          }}
        />
      </div>

      {/* 产物预览抽屉（全局唯一实例）：工具行产物 chip 点击后从右侧滑出 */}
      <ArtifactSheet />
    </div>
  );
}

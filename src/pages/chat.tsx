/**
 * 对话页：main 区展示当前 conversation 的历史 message + AI 输入框。
 * 输入框复用 devl prompt-bar（https://devl.dev/components/prompt-bar）。
 * 数据来自 chat store（IPC 持久化，经 lib/chat 归口），会话列表在侧栏 ConversationTree 中选择。
 */
import { useEffect, useRef, useState } from "react";
import { XIcon } from "lucide-react";
import { PromptBar } from "@/components/prompt-bar";
import { useChatStore, type ChatMessage } from "@/stores/chat";
import { pickFolder } from "@/lib/dialog";
import { cn } from "@/lib/utils";

function MessageBubble({ message }: { message: ChatMessage }) {
  const isUser = message.role === "user";
  return (
    <div className={cn("flex w-full flex-col gap-1", isUser ? "items-end" : "items-start")}>
      <div
        className={cn(
          "max-w-[80%] rounded-2xl px-3.5 py-2 text-sm leading-6 whitespace-pre-wrap",
          isUser
            ? "rounded-br-sm bg-primary text-primary-foreground"
            : "rounded-bl-sm bg-muted text-foreground",
        )}
      >
        {message.content}
      </div>
      <span className="px-1 text-muted-foreground text-xs tabular-nums">{message.createdAt}</span>
    </div>
  );
}

export default function ChatPage() {
  const projects = useChatStore((s) => s.projects);
  const conversations = useChatStore((s) => s.conversations);
  const messages = useChatStore((s) => s.messages);
  const activeConversationId = useChatStore((s) => s.activeConversationId);
  const error = useChatStore((s) => s.error);
  const clearError = useChatStore((s) => s.clearError);
  const bootstrap = useChatStore((s) => s.bootstrap);
  const sendMessage = useChatStore((s) => s.sendMessage);
  const addConversation = useChatStore((s) => s.addConversation);
  const addProject = useChatStore((s) => s.addProject);

  // 启动时从后端拉取项目树与会话列表（store 内部防重入）
  useEffect(() => {
    void bootstrap();
  }, [bootstrap]);

  // 空态下 PromptBar 的目标项目（新会话归属）
  const [newProjectId, setNewProjectId] = useState<string | null>(projects[0]?.id ?? null);

  const conversation = conversations.find((c) => c.id === activeConversationId) ?? null;
  const project = projects.find((p) => p.id === conversation?.projectId) ?? null;
  const list = conversation ? (messages[conversation.id] ?? []) : [];

  // 新消息到达时滚动到底部
  const bottomRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    bottomRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [list.length]);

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

  // 错误提示横幅：IPC 失败时展示 store 记录的语义化错误
  const errorBanner = error ? (
    <div
      aria-label="操作失败提示"
      className="flex shrink-0 items-center justify-between gap-2 rounded-lg border border-destructive/30 bg-destructive/10 px-3 py-2 text-destructive text-xs"
    >
      <span className="min-w-0 truncate">{error}</span>
      <button aria-label="关闭提示" className="shrink-0 opacity-70 hover:opacity-100" onClick={clearError} type="button">
        <XIcon className="size-3.5" />
      </button>
    </div>
  ) : null;

  if (!conversation) {
    // 空态：PromptBar 居中；发送时在选中项目下新建会话并写入消息
    return (
      <div className="flex h-full items-center justify-center">
        <div className="flex w-full max-w-3xl flex-col gap-3">
          {errorBanner}
          <PromptBar
            placeholder="向数据分析助手提问…"
            apps={[]}
            projects={projects}
            defaultProject={newProjectId ?? undefined}
            onProjectChange={setNewProjectId}
            onCreateProject={handleCreateProject}
            onSend={({ text }) => {
              const projectId = newProjectId ?? projects[0]?.id;
              if (!projectId) return;
              // 新建会话成功后再发送（此时 activeConversationId 已是服务端 id）
              void addConversation(projectId)
                .then(() => sendMessage(text))
                .catch(() => {
                  // 错误已由 store 记录并展示
                });
            }}
          />
        </div>
      </div>
    );
  }

  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      {errorBanner}
      {/* 会话头：标题 + 所属项目（本地文件夹） */}
      <div className="flex shrink-0 items-baseline gap-2 border-b pb-3">
        <h1 className="font-medium text-base">{conversation.title}</h1>
        {project && (
          <span className="truncate text-muted-foreground text-xs" title={project.path}>
            {project.name} · {project.path}
          </span>
        )}
      </div>

      {/* 历史消息 */}
      <div className="min-h-0 flex-1 overflow-y-auto">
        <div className="mx-auto flex max-w-3xl flex-col gap-4 py-2">
          {list.map((m) => (
            <MessageBubble key={m.id} message={m} />
          ))}
          <div ref={bottomRef} />
        </div>
      </div>

      {/* AI 输入框（devl prompt-bar）：与消息区同为 max-w-3xl，水平居中 */}
      <div className="mx-auto w-full max-w-3xl pb-1">
        <PromptBar
          placeholder="向数据分析助手提问…"
          apps={[]}
          onSend={({ text }) => sendMessage(text)}
        />
      </div>
    </div>
  );
}

/**
 * ConversationTree：aside 内容区的 project / conversation 树。
 * 适配自 devl file-tree（https://devl.dev/components/file-tree）：
 *   保留其行视觉（chevron、文件夹图标、缩进参考线、展开/收起 spring 动画、
 *   上下键 + 左右键键盘导航、hover/active 底色），裁掉 git 状态、拖拽、
 *   F2 重命名与页脚图例——对话列表用不到。
 *   project（本地文件夹）为文件夹节点，conversation 为文件节点。
 */
import {
  ChevronRightIcon,
  FolderIcon,
  FolderInputIcon,
  FolderOpenIcon,
  MessageSquareIcon,
  MessageSquarePlusIcon,
  Trash2Icon,
} from "lucide-react";
import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import { type KeyboardEvent, useMemo, useRef, useState } from "react";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
  AlertDialogTrigger,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { cn } from "@/lib/utils";
import { type ChatConversation, type ChatProject } from "@/stores/chat";

interface Row {
  kind: "project" | "conversation";
  id: string;
  name: string;
  /** 仅 conversation：所属项目 id */
  projectId?: string;
  /** 仅 conversation：更新时间 */
  updatedAt?: string;
  depth: number;
  parentId: string | null;
  count?: number;
}

const ROW = 28;
const INDENT = 14;

function buildRows(projects: ChatProject[], conversations: ChatConversation[]): Row[] {
  return projects.flatMap((p) => {
    const children = conversations.filter((c) => c.projectId === p.id);
    const projectRow: Row = {
      kind: "project",
      id: p.id,
      name: p.name,
      depth: 0,
      parentId: null,
      count: children.length,
    };
    return [
      projectRow,
      ...children.map((c) => ({
        kind: "conversation" as const,
        id: c.id,
        name: c.title,
        projectId: p.id,
        updatedAt: c.updatedAt,
        depth: 1,
        parentId: p.id,
      })),
    ];
  });
}

export function ConversationTree({
  projects,
  conversations,
  activeConversationId,
  onSelect,
  onNewChat,
  onAddProject,
  onAddConversation,
  onRemoveProject,
  onRemoveConversation,
  className,
}: {
  projects: ChatProject[];
  conversations: ChatConversation[];
  activeConversationId: string | null;
  onSelect: (conversation: ChatConversation) => void;
  /** 头部"新的聊天"按钮回调（在当前会话所属项目下新建，无选中则取第一个项目） */
  onNewChat?: () => void;
  /** 头部"添加项目"按钮回调（项目对应本地文件夹） */
  onAddProject?: () => void;
  /** 项目行内"创建会话"按钮回调 */
  onAddConversation?: (projectId: string) => void;
  /** 项目行内"移除项目"按钮回调（含二次确认，连带其下所有会话） */
  onRemoveProject?: (projectId: string) => void;
  /** 会话行尾"删除会话"按钮回调（含二次确认） */
  onRemoveConversation?: (conversationId: string) => void;
  className?: string;
}) {
  const reduce = useReducedMotion();
  const [expanded, setExpanded] = useState<Set<string>>(
    () => new Set(projects.map((p) => p.id)),
  );
  const rowRefs = useRef(new Map<string, HTMLLIElement>());

  const rows = useMemo(() => buildRows(projects, conversations), [projects, conversations]);
  const visible = useMemo(
    () =>
      rows.filter((r) => r.depth === 0 || expanded.has(r.parentId ?? "")),
    [rows, expanded],
  );

  const toggle = (id: string, open?: boolean) =>
    setExpanded((prev) => {
      const next = new Set(prev);
      const shouldOpen = open ?? !next.has(id);
      if (shouldOpen) next.add(id);
      else next.delete(id);
      return next;
    });

  const focusRow = (id: string) => rowRefs.current.get(id)?.focus();

  const onKeyDown = (e: KeyboardEvent<HTMLUListElement>) => {
    const index = visible.findIndex((r) => r.id === activeConversationId);
    const current = index >= 0 ? visible[index] : undefined;
    const isProject = current?.kind === "project";
    const open = current ? expanded.has(current.id) : false;
    const go = (i: number) => {
      const target = visible[Math.max(0, Math.min(visible.length - 1, i))];
      if (target) focusRow(target.id);
    };
    switch (e.key) {
      case "ArrowDown":
        go(index + 1);
        break;
      case "ArrowUp":
        go(index < 0 ? 0 : index - 1);
        break;
      case "ArrowRight":
        if (isProject && !open) toggle(current.id, true);
        else if (isProject && current.count) go(index + 1);
        break;
      case "ArrowLeft":
        if (isProject && open) toggle(current.id, false);
        else if (current?.parentId) focusRow(current.parentId);
        break;
      case "Enter":
      case " ":
        if (current) (isProject ? toggle(current.id) : onSelect(conversations.find((c) => c.id === current.id)!));
        break;
      default:
        return;
    }
    e.preventDefault();
  };

  return (
    <div
      className={cn(
        "flex w-full flex-col overflow-hidden rounded-lg bg-card text-card-foreground",
        className,
      )}
    >
      <div className="flex items-center gap-2 border-b p-3">
        <p className="min-w-0 flex-1 truncate font-medium text-sm">Projects</p>
        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                aria-label="新的聊天"
                className="relative text-muted-foreground"
                onClick={onNewChat}
                variant="ghost"
                size="icon-xs"
              />
            }
          >
            <MessageSquarePlusIcon className="size-4" />
          </TooltipTrigger>
          <TooltipContent>新的聊天</TooltipContent>
        </Tooltip>
        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                aria-label="添加项目"
                className="relative text-muted-foreground"
                onClick={onAddProject}
                variant="ghost"
                size="icon-xs"
              />
            }
          >
            <FolderInputIcon className="size-4" />
          </TooltipTrigger>
          <TooltipContent>新的项目</TooltipContent>
        </Tooltip>
      </div>
      <div className="p-1.5">
        <ul aria-label="Projects" className="outline-none" onKeyDown={onKeyDown} role="tree">
          <AnimatePresence initial={false}>
            {visible.map((row) => {
              const isProject = row.kind === "project";
              const open = expanded.has(row.id);
              const isActive = !isProject && row.id === activeConversationId;
              return (
                <motion.li
                  animate={{ opacity: 1, height: ROW }}
                  aria-expanded={isProject ? open : undefined}
                  aria-label={row.name}
                  aria-level={row.depth + 1}
                  aria-selected={isActive}
                  className={cn(
                    "group/row relative mb-1 cursor-default select-none overflow-hidden rounded-lg outline-none",
                    "focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset",
                  )}
                  exit={{ opacity: 0, height: 0 }}
                  initial={{ opacity: 0, height: 0 }}
                  key={row.id}
                  layout="position"
                  onClick={() => {
                    if (isProject) toggle(row.id);
                    else onSelect(conversations.find((c) => c.id === row.id)!);
                  }}
                  ref={(el) => {
                    if (el) rowRefs.current.set(row.id, el);
                    else rowRefs.current.delete(row.id);
                  }}
                  role="treeitem"
                  tabIndex={isActive || (!isProject && !activeConversationId) ? 0 : -1}
                  transition={
                    reduce ? { duration: 0 } : { type: "spring", stiffness: 520, damping: 42, mass: 0.7 }
                  }
                >
                  <div
                    className="relative flex h-7 items-center"
                    style={{ paddingLeft: 6 + row.depth * INDENT }}
                  >
                    {isActive && <span aria-hidden className="absolute inset-0 rounded-lg bg-accent" />}
                    {!isActive && (
                      <span aria-hidden className="absolute inset-0 rounded-lg group-hover/row:bg-accent/50" />
                    )}
                    {row.depth > 0 && (
                      <span
                        aria-hidden
                        className="absolute inset-y-0 w-px bg-border"
                        style={{ left: 6 + 7 }}
                      />
                    )}
                    <span className="relative flex w-3.5 shrink-0 items-center justify-center">
                      {isProject && (
                        <ChevronRightIcon
                          aria-hidden
                          className={cn(
                            "size-3.5 text-muted-foreground transition-transform duration-200 motion-reduce:transition-none",
                            open && "rotate-90",
                          )}
                        />
                      )}
                    </span>
                    {isProject ? (
                      open ? (
                        <FolderOpenIcon aria-hidden className="relative ms-1 size-4 shrink-0 text-muted-foreground" />
                      ) : (
                        <FolderIcon aria-hidden className="relative ms-1 size-4 shrink-0 text-muted-foreground" />
                      )
                    ) : (
                      <MessageSquareIcon aria-hidden className="relative ms-1 size-4 shrink-0 text-muted-foreground" />
                    )}
                    <span
                      className={cn(
                        "relative ms-1.5 min-w-0 flex-1 truncate text-sm",
                        isActive ? "text-foreground" : "text-foreground/88",
                      )}
                    >
                      {row.name}
                    </span>
                    {isProject && (
                      <>
                        <AlertDialog>
                          <AlertDialogTrigger
                            render={
                              <Button
                                aria-label={`移除项目「${row.name}」`}
                                className="relative me-1 text-destructive opacity-0 transition-opacity hover:bg-destructive/10 hover:text-destructive focus-visible:opacity-100 group-hover/row:opacity-100"
                                onClick={(e) => e.stopPropagation()}
                                variant="ghost"
                                size="icon-xs"
                              />
                            }
                          >
                            <Trash2Icon className="size-4" />
                          </AlertDialogTrigger>
                          <AlertDialogContent>
                            <AlertDialogHeader>
                              <AlertDialogTitle>移除项目「{row.name}」？</AlertDialogTitle>
                              <AlertDialogDescription>
                                将同时移除该项目下的所有会话与消息，此操作不可撤销。
                              </AlertDialogDescription>
                            </AlertDialogHeader>
                            <AlertDialogFooter>
                              <AlertDialogCancel>取消</AlertDialogCancel>
                              <AlertDialogAction
                                variant="destructive"
                                onClick={() => onRemoveProject?.(row.id)}
                              >
                                移除
                              </AlertDialogAction>
                            </AlertDialogFooter>
                          </AlertDialogContent>
                        </AlertDialog>
                        <Button
                          aria-label={`在「${row.name}」中创建会话`}
                          className="relative me-1 text-muted-foreground opacity-0 transition-opacity focus-visible:opacity-100 group-hover/row:opacity-100"
                          onClick={(e) => {
                            e.stopPropagation();
                            onAddConversation?.(row.id);
                          }}
                          variant="ghost"
                          size="icon-xs"
                        >
                          <MessageSquarePlusIcon className="size-4" />
                        </Button>
                      </>
                    )}
                    {!isProject && (
                      <AlertDialog>
                        <AlertDialogTrigger
                          render={
                            <Button
                              aria-label={`删除会话「${row.name}」`}
                              className="relative me-1.5 text-destructive opacity-0 transition-opacity hover:bg-destructive/10 hover:text-destructive focus-visible:opacity-100 group-hover/row:opacity-100"
                              onClick={(e) => e.stopPropagation()}
                              variant="ghost"
                              size="icon-xs"
                            />
                          }
                        >
                          <Trash2Icon className="size-4" />
                        </AlertDialogTrigger>
                        <AlertDialogContent>
                          <AlertDialogHeader>
                            <AlertDialogTitle>删除会话「{row.name}」？</AlertDialogTitle>
                            <AlertDialogDescription>
                              会话内的全部消息将被删除，此操作不可撤销。
                            </AlertDialogDescription>
                          </AlertDialogHeader>
                          <AlertDialogFooter>
                            <AlertDialogCancel>取消</AlertDialogCancel>
                            <AlertDialogAction
                              variant="destructive"
                              onClick={() => onRemoveConversation?.(row.id)}
                            >
                              删除
                            </AlertDialogAction>
                          </AlertDialogFooter>
                        </AlertDialogContent>
                      </AlertDialog>
                    )}
                  </div>
                </motion.li>
              );
            })}
          </AnimatePresence>
        </ul>
      </div>
    </div>
  );
}

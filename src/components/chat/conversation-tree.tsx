/**
 * ConversationTree：aside 对话模式的 project / conversation 树。
 * 业务适配层：chat store 的项目与会话 → 通用 TreeSidebar（视觉与交互
 * 自 conversation-tree 的 file-tree 适配版抽象而来），本组件只注入
 * 业务数据与行尾动作（新的聊天 / 添加项目 / 创建会话 / 移除项目 / 删除会话）。
 */
import {
  FolderInputIcon,
  MessageSquareIcon,
  MessageSquarePlusIcon,
  Trash2Icon,
} from "lucide-react";
import { useMemo } from "react";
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
import { TreeSidebar, type TreeItem } from "@/components/tree-sidebar";
import { type ChatConversation, type ChatProject } from "@/stores/chat";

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
  const groups = useMemo(
    () => projects.map((p) => ({ id: p.id, name: p.name })),
    [projects],
  );
  const items = useMemo<TreeItem[]>(
    () =>
      conversations.map((c) => ({
        id: c.id,
        groupId: c.projectId,
        name: c.title,
      })),
    [conversations],
  );

  return (
    <TreeSidebar
      title="Projects"
      groups={groups}
      items={items}
      activeItemId={activeConversationId}
      onSelectItem={(item) => onSelect(conversations.find((c) => c.id === item.id)!)}
      itemIcon={MessageSquareIcon}
      headerActions={
        <>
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
        </>
      }
      renderGroupTrailing={(group) => (
        <>
          <AlertDialog>
            <AlertDialogTrigger
              render={
                <Button
                  aria-label={`移除项目「${group.name}」`}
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
                <AlertDialogTitle>移除项目「{group.name}」？</AlertDialogTitle>
                <AlertDialogDescription>
                  将同时移除该项目下的所有会话与消息，此操作不可撤销。
                </AlertDialogDescription>
              </AlertDialogHeader>
              <AlertDialogFooter>
                <AlertDialogCancel>取消</AlertDialogCancel>
                <AlertDialogAction
                  variant="destructive"
                  onClick={() => onRemoveProject?.(group.id)}
                >
                  移除
                </AlertDialogAction>
              </AlertDialogFooter>
            </AlertDialogContent>
          </AlertDialog>
          <Button
            aria-label={`在「${group.name}」中创建会话`}
            className="relative me-1 text-muted-foreground opacity-0 transition-opacity focus-visible:opacity-100 group-hover/row:opacity-100"
            onClick={(e) => {
              e.stopPropagation();
              onAddConversation?.(group.id);
            }}
            variant="ghost"
            size="icon-xs"
          >
            <MessageSquarePlusIcon className="size-4" />
          </Button>
        </>
      )}
      renderItemTrailing={(item) => (
        <AlertDialog>
          <AlertDialogTrigger
            render={
              <Button
                aria-label={`删除会话「${item.name}」`}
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
              <AlertDialogTitle>删除会话「{item.name}」？</AlertDialogTitle>
              <AlertDialogDescription>
                会话内的全部消息将被删除，此操作不可撤销。
              </AlertDialogDescription>
            </AlertDialogHeader>
            <AlertDialogFooter>
              <AlertDialogCancel>取消</AlertDialogCancel>
              <AlertDialogAction
                variant="destructive"
                onClick={() => onRemoveConversation?.(item.id)}
              >
                删除
              </AlertDialogAction>
            </AlertDialogFooter>
          </AlertDialogContent>
        </AlertDialog>
      )}
      className={className}
    />
  );
}

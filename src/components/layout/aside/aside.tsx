/**
 * 侧边栏（aside）：常驻侧栏 + 收起后的悬停抽屉。
 *   - SidebarContent：侧栏内容（按 dock mode 分发各域树 + 底部 AppDock），
 *     常驻侧栏与收起后的抽屉共用
 *   - Sidebar / CollapsedSidebar：两种呈现形态
 * dock mode ↔ 路由映射也归口在此（modeFromPath 供布局层反推选中态）。
 */
import { useState } from "react";
import { useNavigate } from "react-router";
import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import { PanelLeftCloseIcon, PanelLeftOpenIcon } from "lucide-react";
import { Button } from "@/components/ui/button";
import { useChatStore } from "@/stores/chat";
import { pickFolder } from "@/lib/dialog";
import { AppDock, type AppMode } from "./app-dock";
import { ConversationTree } from "@/components/chat/conversation-tree";
import { DataSourceTree } from "@/components/data/datasource-tree";
import { DashboardTree } from "@/components/dashboard/dashboard-tree";
import { ReportTree } from "@/components/report/report-tree";

/** dock mode ↔ 路由映射：dock 选中态由 URL 反推，点击跳转到对应页面 */
const MODE_TO_PATH: Record<AppMode, string> = {
  chat: "/chat",
  data: "/data",
  dashboard: "/dashboard",
  report: "/report",
};

/** 由当前路由反推 dock 选中态（/settings 等页面无选中项返回 null） */
export function modeFromPath(pathname: string): AppMode | null {
  if (pathname.startsWith("/chat")) return "chat";
  if (pathname.startsWith("/data")) return "data";
  if (pathname.startsWith("/dashboard")) return "dashboard";
  if (pathname.startsWith("/report")) return "report";
  return null;
}

// 抽屉滑入缓动（取自 devl cart-drawer）
const DRAWER_EASE = [0.32, 0.72, 0, 1] as const;

/** 侧栏内容（chat 模式：项目/会话树；底部 AppDock），常驻侧栏与收起后的抽屉共用 */
const SidebarContent = ({
  expanded,
  onToggle,
  mode,
}: {
  expanded: boolean;
  onToggle: () => void;
  mode: AppMode | null;
}) => {
  const nav = useNavigate();
  const projects = useChatStore((s) => s.projects);
  const conversations = useChatStore((s) => s.conversations);
  const activeId = useChatStore((s) => s.activeConversationId);
  const selectConversation = useChatStore((s) => s.selectConversation);
  const addProject = useChatStore((s) => s.addProject);
  const addConversation = useChatStore((s) => s.addConversation);
  const removeProject = useChatStore((s) => s.removeProject);
  const removeConversation = useChatStore((s) => s.removeConversation);

  // 添加项目：系统文件夹选择器 → 以文件夹名作为项目名；
  // 失败（如路径已存在）由 store 记录 error，此处中止流程避免 unhandled rejection
  const handleAddProject = async () => {
    const path = await pickFolder("选择项目文件夹");
    if (!path) return;
    const name = path.split("/").filter(Boolean).pop() ?? path;
    try {
      await addProject({ name, path });
    } catch {
      // 错误已由 store 记录并展示
    }
  };

  // 头部"新的聊天"：在当前会话所属项目下新建，无选中则取第一个项目
  const handleNewChat = () => {
    const projectId =
      conversations.find((c) => c.id === activeId)?.projectId ?? projects[0]?.id;
    if (projectId) {
      void addConversation(projectId).catch(() => {
        // 错误已由 store 记录并展示
      });
    }
  };

  return (
    <>
      {/* 内容区按 dock mode 分发各域树（业务组装在各域树组件内） */}
      {mode === "chat" ? (
        <ConversationTree
          projects={projects}
          conversations={conversations}
          activeConversationId={activeId}
          onSelect={(c) => selectConversation(c.id)}
          onNewChat={handleNewChat}
          onAddProject={() => void handleAddProject()}
          onAddConversation={(projectId) =>
            void addConversation(projectId).catch(() => {
              // 错误已由 store 记录并展示
            })
          }
          onRemoveProject={removeProject}
          onRemoveConversation={removeConversation}
          className="min-h-0 flex-1 overflow-y-auto"
        />
      ) : mode === "data" ? (
        <DataSourceTree className="min-h-0 flex-1 overflow-y-auto" />
      ) : mode === "dashboard" ? (
        <DashboardTree className="min-h-0 flex-1 overflow-y-auto" />
      ) : mode === "report" ? (
        <ReportTree className="min-h-0 flex-1 overflow-y-auto" />
      ) : (
        <div className="flex flex-col gap-2 min-h-0 flex-1">
          {/* 其他模式（/settings 等）无侧栏内容 */}
        </div>
      )}
      {/* 功能导航，类似APP底部导航栏；expanded 时按钮为收起，收起后抽屉里按钮为展开 */}
      <AppDock
        mode={mode ?? "chat"}
        onModeChange={(m) => nav(MODE_TO_PATH[m])}
        trailing={
          <Button
            size="icon-sm"
            variant={"ghost"}
            title={expanded ? "收起侧栏" : "展开侧栏"}
            aria-label={expanded ? "收起侧栏" : "展开侧栏"}
            onClick={onToggle}
          >
            {expanded ? <PanelLeftCloseIcon /> : <PanelLeftOpenIcon />}
          </Button>
        }
      />
    </>
  );
};

export function Sidebar({
  collapsed,
  onToggle,
  mode,
}: {
  collapsed: boolean;
  onToggle: () => void;
  mode: AppMode | null;
}) {
  if (collapsed) {
    return <CollapsedSidebar onExpand={() => onToggle()} mode={mode} />;
  }
  return (
    <aside className="p-4 pt-0 relative z-10 flex w-74 shrink-0 flex-col justify-between gap-3">
      <SidebarContent expanded onToggle={onToggle} mode={mode} />
    </aside>
  );
}

/**
 * 收起态侧栏：左缘一条细热区，鼠标移入弹出抽屉（滑入动画借自 devl
 * cart-drawer 的 motion 面板），移出热区与抽屉即收回。抽屉内的展开
 * 按钮点击后回到常驻侧栏。
 */
function CollapsedSidebar({ onExpand, mode }: { onExpand: () => void; mode: AppMode | null }) {
  const [open, setOpen] = useState(false);
  const reduce = useReducedMotion();

  return (
    // 外层同时包住热区与抽屉：指针在其子树内移动不触发 pointerleave，
    // 离开热区/抽屉（进入内容区或移出窗口）才整体收回
    <div className="relative shrink-0" onPointerLeave={() => setOpen(false)}>
      {/* 热区：贴窗口左缘的 16px 细条 */}
      <div
        className="w-4 h-full"
        onPointerEnter={() => setOpen(true)}
      />
      <AnimatePresence>
        {open && (
          <motion.div
            key="drawer"
            aria-label="侧边栏抽屉"
            className="absolute top-0 bottom-4 left-4 z-20 flex w-74 flex-col justify-between rounded-lg bg-background/95 backdrop-blur-md shadow-lg p-2 outline-none"
            initial={reduce ? { opacity: 0 } : { x: "-100%" }}
            animate={{ x: 0 }}
            exit={reduce ? { opacity: 0 } : { x: "-100%", transition: { duration: 0.22, ease: DRAWER_EASE } }}
            transition={{ duration: 0.28, ease: DRAWER_EASE }}
            onKeyDown={(e) => e.key === "Escape" && setOpen(false)}
            tabIndex={-1}
          >
            <SidebarContent expanded={false} onToggle={() => { setOpen(false); onExpand(); }} mode={mode} />
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}

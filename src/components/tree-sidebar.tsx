/**
 * TreeSidebar：通用树形侧边栏（业务数据与组件分离）。
 * 适配自 devl file-tree（https://devl.dev/components/file-tree），经 conversation-tree
 * 抽象而来：保留行视觉（chevron、文件夹图标、缩进参考线、展开/收起 spring 动画、
 * 上下键 + 左右键键盘导航、hover/active 底色），业务语义（对话 / 数据源 / 仪表板 /
 * 报告）由各域树组件注入 groups / items 与行尾动作，本组件零业务知识。
 */
import {
  ChevronRightIcon,
  FolderIcon,
  FolderOpenIcon,
  type LucideIcon,
} from "lucide-react";
import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import {
  type KeyboardEvent,
  type ReactNode,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { cn } from "@/lib/utils";

/** 分组节点（如项目） */
export interface TreeGroup {
  id: string;
  name: string;
}

/** 条目节点（如会话 / 数据源表）；id 须全局唯一 */
export interface TreeItem {
  id: string;
  groupId: string;
  name: string;
  /** 行尾弱化文字（如行数、更新时间） */
  hint?: string;
}

interface Row {
  kind: "group" | "item";
  id: string;
  name: string;
  hint?: string;
  depth: number;
  parentId: string | null;
  count?: number;
}

const ROW = 28;
const INDENT = 14;

/** 构建 group → item 两层扁平行序（导出供纯函数测试） */
export function buildRows(groups: TreeGroup[], items: TreeItem[]): Row[] {
  return groups.flatMap((g) => {
    const children = items.filter((i) => i.groupId === g.id);
    return [
      {
        kind: "group" as const,
        id: g.id,
        name: g.name,
        depth: 0,
        parentId: null,
        count: children.length,
      },
      ...children.map((i) => ({
        kind: "item" as const,
        id: i.id,
        name: i.name,
        hint: i.hint,
        depth: 1,
        parentId: g.id,
      })),
    ];
  });
}

export function TreeSidebar({
  title,
  groups,
  items,
  activeItemId,
  onSelectItem,
  itemIcon: ItemIcon,
  headerActions,
  renderGroupTrailing,
  renderItemTrailing,
  className,
}: {
  title: string;
  groups: TreeGroup[];
  items: TreeItem[];
  activeItemId: string | null;
  onSelectItem: (item: TreeItem) => void;
  /** 条目图标（分组固定为文件夹图标） */
  itemIcon: LucideIcon;
  /** 标题行右侧动作按钮 */
  headerActions?: ReactNode;
  /** 分组行尾按钮（如"新增/移除"） */
  renderGroupTrailing?: (group: TreeGroup) => ReactNode;
  /** 条目行尾按钮（如"删除"） */
  renderItemTrailing?: (item: TreeItem) => ReactNode;
  className?: string;
}) {
  const reduce = useReducedMotion();
  const [expanded, setExpanded] = useState<Set<string>>(
    () => new Set(groups.map((g) => g.id)),
  );
  const rowRefs = useRef(new Map<string, HTMLLIElement>());

  // 异步加载后新出现的分组自动展开（手动收起的分组不在此列，id 已在集合中）
  useEffect(() => {
    setExpanded((prev) => {
      const missing = groups.filter((g) => !prev.has(g.id));
      if (missing.length === 0) return prev;
      const next = new Set(prev);
      for (const g of missing) next.add(g.id);
      return next;
    });
  }, [groups]);

  const rows = useMemo(() => buildRows(groups, items), [groups, items]);
  const visible = useMemo(
    () =>
      rows.filter((r) => r.depth === 0 || expanded.has(r.parentId ?? "")),
    [rows, expanded],
  );
  const groupById = useMemo(() => new Map(groups.map((g) => [g.id, g])), [groups]);
  const itemById = useMemo(() => new Map(items.map((i) => [i.id, i])), [items]);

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
    const index = visible.findIndex((r) => r.id === activeItemId);
    const current = index >= 0 ? visible[index] : undefined;
    const isGroup = current?.kind === "group";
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
        if (isGroup && !open) toggle(current.id, true);
        else if (isGroup && current.count) go(index + 1);
        break;
      case "ArrowLeft":
        if (isGroup && open) toggle(current.id, false);
        else if (current?.parentId) focusRow(current.parentId);
        break;
      case "Enter":
      case " ":
        if (current) {
          if (isGroup) toggle(current.id);
          else {
            const item = itemById.get(current.id);
            if (item) onSelectItem(item);
          }
        }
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
        <p className="min-w-0 flex-1 truncate font-medium text-sm">{title}</p>
        {headerActions}
      </div>
      <div className="p-1.5">
        <ul aria-label={title} className="outline-none" onKeyDown={onKeyDown} role="tree">
          <AnimatePresence initial={false}>
            {visible.map((row) => {
              const isGroup = row.kind === "group";
              const open = expanded.has(row.id);
              const isActive = !isGroup && row.id === activeItemId;
              return (
                <motion.li
                  animate={{ opacity: 1, height: ROW }}
                  aria-expanded={isGroup ? open : undefined}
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
                    if (isGroup) toggle(row.id);
                    else {
                      const item = itemById.get(row.id);
                      if (item) onSelectItem(item);
                    }
                  }}
                  ref={(el) => {
                    if (el) rowRefs.current.set(row.id, el);
                    else rowRefs.current.delete(row.id);
                  }}
                  role="treeitem"
                  tabIndex={isActive || (!isGroup && !activeItemId) ? 0 : -1}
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
                      {isGroup && (
                        <ChevronRightIcon
                          aria-hidden
                          className={cn(
                            "size-3.5 text-muted-foreground transition-transform duration-200 motion-reduce:transition-none",
                            open && "rotate-90",
                          )}
                        />
                      )}
                    </span>
                    {isGroup ? (
                      open ? (
                        <FolderOpenIcon aria-hidden className="relative ms-1 size-4 shrink-0 text-muted-foreground" />
                      ) : (
                        <FolderIcon aria-hidden className="relative ms-1 size-4 shrink-0 text-muted-foreground" />
                      )
                    ) : (
                      <ItemIcon aria-hidden className="relative ms-1 size-4 shrink-0 text-muted-foreground" />
                    )}
                    <span
                      className={cn(
                        "relative ms-1.5 min-w-0 flex-1 truncate text-sm",
                        isActive ? "text-foreground" : "text-foreground/88",
                      )}
                    >
                      {row.name}
                      {/* 弱化提示紧随名称（右侧留给行尾动作按钮） */}
                      {!isGroup && row.hint && (
                        <span
                          aria-hidden
                          className="ms-1.5 shrink-0 text-xs font-normal text-muted-foreground"
                        >
                          {row.hint}
                        </span>
                      )}
                    </span>
                    {isGroup &&
                      renderGroupTrailing?.(
                        groupById.get(row.id) ?? { id: row.id, name: row.name },
                      )}
                    {!isGroup &&
                      renderItemTrailing?.(
                        itemById.get(row.id) ?? { id: row.id, groupId: row.parentId ?? "", name: row.name },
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

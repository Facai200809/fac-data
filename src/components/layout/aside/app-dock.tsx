/**
 * AppDock：侧边栏底部导航，基于 devl.dev/motion/magnetic 演示复刻。
 * 结构：MagneticField（磁吸场）→ 药丸导航（按钮磁吸，group 保证只有
 * 离指针最近的一个被吸引）→ 图标再套一层小 Magnetic 产生差速漂移；
 * 上方一行说明文字随悬停项淡入切换（AnimatePresence）。
 * 相对原版的改动：说明文字在导航上方、导航圆角 rounded-lg、按钮缩小为
 * size-8 / 图标 size-4 / 内边距 p-1，选中态用主题色 bg-primary。
 */
import { AnimatePresence, motion } from "motion/react";
import { useState, type ReactNode } from "react";
import {
  DatabaseIcon,
  MessageSquareIcon,
  type LucideIcon,
  ChartPieIcon,
  FileArchiveIcon,
} from "lucide-react";
import { Magnetic, MagneticField } from "@/components/ui/magnetic";
import { DotDivider } from "@/components/ui/dot-divider";

export type AppMode = "chat" | "data" | "dashboard" | "report";

interface DockItem {
  label: string;
  hint: string;
  icon: LucideIcon;
  mode: AppMode;
}

const DOCK_ITEMS: DockItem[] = [
  { label: "对话", hint: "开始新的分析对话", icon: MessageSquareIcon, mode: "chat" },
  { label: "数据源", hint: "管理数据库连接与导入", icon: DatabaseIcon, mode: "data" },
  { label: "仪表板", hint: "总览关键指标", icon: ChartPieIcon, mode: "dashboard" },
  { label: "报告", hint: "报告与产物文件", icon: FileArchiveIcon, mode: "report" },
];

// 磁吸参数（手动调优）：max 最大偏移 px，radius 影响半径 px（指针多近开始吸），strength 力度 0~1
const ICON_MAGNETIC = { max: 2, radius: 12, strength: 0.2 }; // 按钮层
const BTN_MAGNETIC = { max: 1, radius: 6, strength: 0.1 }; // 图标层（差速漂移）

/**
 * mode 由布局层按当前路由受控传入，点击仅回调 onModeChange
 * （布局层负责映射到路由跳转），保证 dock 选中态与 URL 一致。
 */
export function AppDock({
  trailing,
  mode,
  onModeChange,
}: {
  trailing?: ReactNode;
  mode: AppMode;
  onModeChange: (mode: AppMode) => void;
}) {
  const [hovered, setHovered] = useState<number | null>(null);
  const current = hovered === null ? null : DOCK_ITEMS[hovered];

  return (
    <MagneticField className="flex w-full flex-col items-center gap-3">
     
      <div className="relative h-2 flex items-center justify-center w-full text-center text-muted-foreground text-xs">
        <AnimatePresence initial={false} mode="popLayout">
          <motion.p
            animate={{ opacity: 1, y: 0 }}
            className="absolute inset-x-0 whitespace-nowrap"
            exit={{ opacity: 0, y: -3, transition: { duration: 0.12 } }}
            initial={{ opacity: 0, y: 3 }}
            key={current?.label ?? "idle"}
            transition={{ duration: 0.18, ease: [0.23, 1, 0.32, 1] }}
          >
            {current ? (
              <>
                <span className="font-medium text-foreground">{current.label}</span> · {current.hint}
              </>
            ) : (
               <DotDivider />
            )}
          </motion.p>
        </AnimatePresence>
      </div>
      <nav
        aria-label="App"
        className="flex w-full items-center justify-between rounded-lg bg-background p-1"
        onPointerLeave={() => setHovered(null)}
      >
        {DOCK_ITEMS.map((item, i) => (
          <Magnetic group="dock" key={item.mode} max={BTN_MAGNETIC.max} radius={BTN_MAGNETIC.radius} strength={BTN_MAGNETIC.strength}>
            <button
              aria-label={item.label}
              className="relative grid size-7 cursor-pointer place-items-center rounded-lg text-muted-foreground outline-none transition-[color,background-color,scale] duration-150 focus-visible:ring-2 focus-visible:ring-ring active:scale-[0.94] data-[hovered]:bg-muted data-[hovered]:text-foreground data-[active]:bg-primary data-[active]:text-primary-foreground"
              data-hovered={hovered === i && mode !== item.mode ? "" : undefined}
              data-active={mode === item.mode ? "" : undefined}
              onBlur={() => setHovered(null)}
              onFocus={() => setHovered(i)}
              onPointerEnter={(e) => e.pointerType === "mouse" && setHovered(i)}
              onClick={() => onModeChange(item.mode)}
              type="button"
            >
              <Magnetic max={ICON_MAGNETIC.max} radius={ICON_MAGNETIC.radius} strength={ICON_MAGNETIC.strength}>
                <item.icon className="size-3.5" />
              </Magnetic>
            </button>
          </Magnetic>
        ))}
        {/* 尾部附加项（如收起侧栏按钮）：竖线分隔 + 参与磁吸，但不参与选中态 */}
        {trailing ? (
          <>
            <span aria-hidden className="mx-1 h-4 w-px shrink-0 bg-muted-foreground/30" />
            <Magnetic group="dock" max={BTN_MAGNETIC.max} radius={BTN_MAGNETIC.radius} strength={BTN_MAGNETIC.strength}>
              {trailing}
            </Magnetic>
          </>
        ) : null}
      </nav>

    </MagneticField>
  );
}

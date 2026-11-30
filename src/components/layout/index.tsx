/**
 * 根布局：悬浮玻璃卡片（阴影 + 毛玻璃 + 流动渐变光晕/粒子流）
 *   外层透明容器（窗口无边框透明，卡片悬浮于桌面之上）
 *   卡片内：极光光晕层 → 侧边菜单 / 顶栏（拖拽区）/ 内容出口
 * 菜单由 routes.tsx 的配置驱动（与路由树同源）。
 */
import { useEffect } from "react";
import { Outlet, useLocation, useNavigate } from "react-router";
import { Moon, Minus, Plus, Settings, Sun, SunMoon, X, Bot } from "lucide-react";
import { Button } from "@/components/ui/button";
import { useSystemStore, type ThemeMode } from "@/stores/system";
import { toggleThemeWithTransition } from "@/lib/theme";
import { closeWindow, minimizeWindow, toggleMaximizeWindow } from "@/lib/window";
import styles from "./index.module.css";
import LogoLight from "@/assets/svgs/white-full-text-logo.svg";
import LogoDark from "@/assets/svgs/black-full-text-logo.svg";
import { useResolvedTheme } from "@/hooks/use-resolved-theme";
import { useChatStore } from "@/stores/chat";
import { Sidebar, modeFromPath } from "./aside/aside";


function WindowControls() {
  // macOS 红绿灯：彩色圆点 + 悬停浮现符号（_macOS 惯例左起：关/最小化/最大化）
  const icon =
    "size-2.5 text-black/60 opacity-0 transition-opacity group-hover:opacity-100";
  const resolvedTheme = useResolvedTheme(); // "dark" | "light"，auto 已解析
  return (
    <div className="flex items-center gap-2">
      <Button
        size="icon-xs"
        className="group size-4 rounded-full bg-[#ff5f57] hover:bg-[#e0443e]"
        aria-label="关闭"
        onClick={closeWindow}
      >
        <X className={icon} />
      </Button>
      <Button
        size="icon-xs"
        className="group size-4 rounded-full bg-[#febc2e] hover:bg-[#e5a722]"
        aria-label="最小化"
        onClick={minimizeWindow}
      >
        <Minus className={icon} />
      </Button>
      <Button
        size="icon-xs"
        className="group size-4 rounded-full bg-[#28c840] hover:bg-[#1fab33]"
        aria-label="最大化"
        onClick={toggleMaximizeWindow}
      >
        <Plus className={icon} />
      </Button>
      {/* Fac-ai 图标 */}
      <span aria-hidden className="mx-1 h-4 w-px shrink-0 bg-muted-foreground/30" />
      <div className="rounded h-4 flex items-center justify-center" style={{ width: '100%', background: 'var(--color-primary)' }}>
        <img
          src={resolvedTheme === "light" ? LogoLight : LogoDark}
          alt="Fac-ai"
          className="h-4"
        />
      </div>
    </div>
  );
}

/** 主题循环顺序：auto → light → dark（ADR-005） */
const THEME_CYCLE: Record<ThemeMode, ThemeMode> = {
  auto: "light",
  light: "dark",
  dark: "auto",
};

const THEME_META: Record<ThemeMode, { icon: typeof Sun; label: string }> = {
  auto: { icon: SunMoon, label: "跟随系统" },
  light: { icon: Sun, label: "浅色模式" },
  dark: { icon: Moon, label: "深色模式" },
};

const ThemeToggleButton = () => {
  const theme = useSystemStore((s) => s.theme);
  const setTheme = useSystemStore((s) => s.setTheme);
  const { icon: Icon, label } = THEME_META[theme];
  return (
    <Button
      size="icon"
      className="rounded-full"
      variant={"ghost"}
      title={`主题：${label}（点击切换）`}
      aria-label={`主题：${label}`}
      onClick={() => {
        const next = THEME_CYCLE[theme];
        void toggleThemeWithTransition(() => setTheme(next));
      }}
    >
      <Icon />
    </Button>
  );
};

const TopToolBar = () => {
  const nav = useNavigate();
  return (
    <div className="flex items-center justify-end gap-2">
      <Button
        size="icon"
        className="rounded-full"
        variant={"ghost"}
      >
        <Bot />
      </Button>
      <ThemeToggleButton />
      <Button
        size="icon"
        className="rounded-full"
        variant={"ghost"}
        title="设置"
        aria-label="设置"
        onClick={() => nav("/settings")}
      >
        <Settings />
      </Button>
      
    </div>
  )
};


export function RootLayout() {
  // 全局侧栏收起开关（system store）：false = 常驻，true = 左缘热区 + 悬停抽屉；
  // 设置页等自带模块侧栏的页面临时拨为 true，离开时恢复原值
  const sidebarCollapsed = useSystemStore((s) => s.sidebarCollapsed);
  const setSidebarCollapsed = useSystemStore((s) => s.setSidebarCollapsed);
  const pathname = useLocation().pathname;
  // dock 选中态由当前路由反推，保证与 URL 一致（/settings 等页面无选中项）
  const mode = modeFromPath(pathname);
  // 项目树启动加载上移到布局层：对话/数据源/仪表板/报告各域树都依赖项目列表
  // （store 内部防重入）
  const bootstrap = useChatStore((s) => s.bootstrap);
  useEffect(() => {
    void bootstrap();
  }, [bootstrap]);

  return (
    /* 窗口即卡片（ADR-005 后续调整）：原生磨砂 + 系统阴影由 tauri.conf.json
       windowEffects/shadow 提供，圆角由 windowEffects.radius（16px）与 rounded-2xl 对齐 */
    <div className="h-screen overflow-hidden">
      {/* 内容容器：rounded-2xl 保证网页层背景不溢出原生圆角 */}
      <div className="relative flex flex-col h-full overflow-hidden rounded-2xl">
        {/* 对角线渐变光晕层：亮斑沿周长缓慢旋转 */}
        <div aria-hidden className="pointer-events-none absolute inset-0 overflow-hidden">
          <div className={styles.auroraLayer} />
        </div>

        {/* 无边框窗口：顶栏即拖拽区（data-tauri-drag-region），右侧为窗口控制 */}
        <header
          data-tauri-drag-region
          className="flex h-10 shrink-0 items-center justify-between p-2"
        >
          <WindowControls />
          <TopToolBar />
        </header>

        <div className="relative z-10 flex min-h-0 min-w-0 flex-1 flex-row">
          {/* 侧边菜单：常驻 或 收起后的悬停抽屉（设置页拨全局开关收起，抽屉仍可用） */}
          <Sidebar collapsed={sidebarCollapsed} onToggle={() => setSidebarCollapsed(!sidebarCollapsed)} mode={mode} />
          <main className="min-h-0 flex-1 overflow-y-auto pr-4 pb-4">
            <div className="w-full bg-background h-full rounded-lg p-4">
              <Outlet />
            </div>
          </main>
        </div>
      </div>
    </div>
  );
}

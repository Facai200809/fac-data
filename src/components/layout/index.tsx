/**
 * 根布局：悬浮玻璃卡片（阴影 + 毛玻璃 + 流动渐变光晕/粒子流）
 *   外层透明容器（窗口无边框透明，卡片悬浮于桌面之上）
 *   卡片内：极光光晕层 → 侧边菜单 / 顶栏（拖拽区）/ 内容出口
 * 菜单由 routes.tsx 的配置驱动（与路由树同源）。
 */
import { NavLink, Outlet } from "react-router";
import { Minus, Square, X } from "lucide-react";

import { appRoutes, type AppRoute } from "@/router/routes";
import { cn } from "@/lib/utils";
import { closeWindow, minimizeWindow, toggleMaximizeWindow } from "@/lib/window";
import styles from "./index.module.css";

function MenuList({ routes, depth = 0 }: { routes: AppRoute[]; depth?: number }) {
  return (
    <>
      {routes
        .filter((r) => !r.hidden)
        .map((route) => {
          const Icon = route.icon;

          // 分组：渲染标题 + 递归子项
          if (route.children?.length) {
            return (
              <div key={route.path} className="mt-4 first:mt-1">
                <div className="flex items-center gap-2 px-3 py-1.5 text-xs font-medium text-muted-foreground">
                  {Icon ? <Icon className="size-3.5" /> : null}
                  {route.title}
                </div>
                <MenuList routes={route.children} depth={depth + 1} />
              </div>
            );
          }

          // 叶子：可点击菜单项
          return (
            <NavLink
              key={route.path}
              to={route.path}
              className={({ isActive }) =>
                cn(
                  "flex items-center gap-2 rounded-md px-3 py-2 text-sm transition-colors",
                  depth > 0 && "pl-7",
                  isActive
                    ? "bg-accent/70 font-medium text-accent-foreground"
                    : "text-foreground/70 hover:bg-accent/40",
                )
              }
            >
              {Icon ? <Icon className="size-4 shrink-0" /> : null}
              <span>{route.title}</span>
            </NavLink>
          );
        })}
    </>
  );
}

function WindowControls() {
  const btn =
    "flex h-10 w-11 items-center justify-center text-foreground/60 hover:bg-accent/50 hover:text-foreground";
  return (
    <div className="flex">
      <button type="button" aria-label="最小化" className={btn} onClick={minimizeWindow}>
        <Minus className="size-4" />
      </button>
      <button type="button" aria-label="最大化" className={btn} onClick={toggleMaximizeWindow}>
        <Square className="size-3" />
      </button>
      <button
        type="button"
        aria-label="关闭"
        className={`${btn} hover:bg-destructive hover:text-destructive-foreground`}
        onClick={closeWindow}
      >
        <X className="size-4" />
      </button>
    </div>
  );
}

export function RootLayout() {
  return (
    /* 外层透明留边：让卡片的圆角与投影悬浮在窗口内、透出桌面 */
    <div className="h-screen overflow-hidden p-1">
      {/* 玻璃卡片：浮雕阴影（高光 + 紧贴落影），视觉效果在 index.module.css */}
      <div
        className={`relative flex h-full overflow-hidden rounded-2xl ${styles.card}`}
      >
        {/* 对角线渐变光晕层：亮斑沿周长缓慢旋转 */}
        <div aria-hidden className="pointer-events-none absolute inset-0 overflow-hidden">
          <div className={styles.auroraLayer} />
        </div>

        {/* 侧边菜单 */}
        <aside className="relative z-10 flex w-56 shrink-0 flex-col border-r border-border/50">
          <div className="px-4 py-3 text-sm font-semibold tracking-wide">fac-data</div>
          <nav className="flex-1 overflow-y-auto px-2 pb-4">
            <MenuList routes={appRoutes} />
          </nav>
        </aside>

        <div className="relative z-10 flex min-w-0 flex-1 flex-col">
          {/* 无边框窗口：顶栏即拖拽区（data-tauri-drag-region），右侧为窗口控制 */}
          <header
            data-tauri-drag-region
            className="flex h-10 shrink-0 items-center justify-end border-b border-border/50"
          >
            <WindowControls />
          </header>
          <main className="min-h-0 flex-1 overflow-y-auto p-6">
            <Outlet />
          </main>
        </div>
      </div>
    </div>
  );
}

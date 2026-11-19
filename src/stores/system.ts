/**
 * system store：全局系统偏好（ADR-005）
 *   theme：dark | light | auto（auto 跟随系统 prefers-color-scheme），persist 到 localStorage
 *   sidebarCollapsed：全局侧栏收起开关（false = 常驻，true = 左缘热区 + 悬停抽屉）；
 *     设置页等自带模块侧栏的页面临时拨为 true，离开时恢复原值
 */
import { create } from "zustand";
import { persist } from "zustand/middleware";

export type ThemeMode = "dark" | "light" | "auto";

interface SystemState {
  theme: ThemeMode;
  setTheme: (theme: ThemeMode) => void;
  /** 全局侧栏收起开关（非永久隐藏：收起后仍有左缘热区滑入抽屉） */
  sidebarCollapsed: boolean;
  setSidebarCollapsed: (collapsed: boolean) => void;
}

export const useSystemStore = create<SystemState>()(
  persist(
    (set) => ({
      theme: "auto",
      setTheme: (theme) => set({ theme }),
      sidebarCollapsed: false,
      setSidebarCollapsed: (collapsed) => set({ sidebarCollapsed: collapsed }),
    }),
    { name: "system" },
  ),
);

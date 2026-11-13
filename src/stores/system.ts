/**
 * system store：全局系统偏好（ADR-005）
 *   一期仅 theme 一个变量，取值 dark | light | auto
 *   - auto：跟随系统 prefers-color-scheme
 *   - persist 到 localStorage，重启保留
 */
import { create } from "zustand";
import { persist } from "zustand/middleware";

export type ThemeMode = "dark" | "light" | "auto";

interface SystemState {
  theme: ThemeMode;
  setTheme: (theme: ThemeMode) => void;
}

export const useSystemStore = create<SystemState>()(
  persist(
    (set) => ({
      theme: "auto",
      setTheme: (theme) => set({ theme }),
    }),
    { name: "system" },
  ),
);

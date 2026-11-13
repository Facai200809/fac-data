/**
 * 主题外观：将 store 中的 theme 状态同步到 html.dark 类
 *   - 驱动 index.css 的 .dark token 组（卡片玻璃、菜单等全部自动适配）
 *   - dark/light 为手动覆盖，auto 跟随系统 prefers-color-scheme
 *   - 状态归 src/stores/system.ts（ADR-005），本文件只负责 DOM 副作用
 */
import { flushSync } from "react-dom";
import { getCurrentWindow } from "@tauri-apps/api/window";

import { useSystemStore, type ThemeMode } from "@/stores/system";

/** 把应用主题同步到窗口外观：驱动原生磨砂（NSVisualEffectView 材质跟随 NSAppearance） */
function syncWindowAppearance(theme: ThemeMode): void {
  void getCurrentWindow().setTheme(theme === "auto" ? null : theme);
}

/** 应用单个主题模式到 DOM，返回取消函数（auto 模式挂载 mq 监听） */
function applyTheme(theme: ThemeMode): () => void {
  const mq = window.matchMedia("(prefers-color-scheme: dark)");
  const apply = () =>
    document.documentElement.classList.toggle(
      "dark",
      theme === "dark" || (theme === "auto" && mq.matches),
    );
  apply();
  if (theme !== "auto") return () => {};
  mq.addEventListener("change", apply);
  return () => mq.removeEventListener("change", apply);
}

/** 启动 store → DOM 的主题同步，返回整体清理函数 */
export function initThemeSync(): () => void {
  syncWindowAppearance(useSystemStore.getState().theme);
  let cancel = applyTheme(useSystemStore.getState().theme);
  const unsubStore = useSystemStore.subscribe((state, prev) => {
    if (state.theme === prev.theme) return;
    syncWindowAppearance(state.theme);
    cancel();
    cancel = applyTheme(state.theme);
  });
  return () => {
    unsubStore();
    cancel();
  };
}

/**
 * 带圆形扩散动画的主题切换：从点击坐标处 clip-path circle 揭示新主题（View Transitions API）
 *   - 浏览器不支持（如 macOS 15 以下的 WKWebView）时优雅降级为直接切换
 *   - apply 必须同步改 DOM：flushSync 绕过 React 批量更新，保证旧/新截图时机正确
 */
export async function toggleThemeWithTransition(
  apply: () => void,
  x = window.innerWidth / 2,
  y = window.innerHeight / 2,
): Promise<void> {
  if (!document.startViewTransition) {
    apply();
    return;
  }
  const transition = document.startViewTransition(() => flushSync(apply));
  // 半径取点击点到最远角的距离，保证扩散覆盖全屏
  const radius = Math.hypot(
    Math.max(x, window.innerWidth - x),
    Math.max(y, window.innerHeight - y),
  );
  await transition.ready;
  document.documentElement.animate(
    {
      clipPath: [
        `circle(0px at ${x}px ${y}px)`,
        `circle(${radius}px at ${x}px ${y}px)`,
      ],
    },
    {
      duration: 500,
      easing: "ease-in-out",
      pseudoElement: "::view-transition-new(root)",
    },
  );
}

/**
 * 解析后的真实主题（ADR-005）：theme=auto 时由系统决定，
 * 真值以 html.dark 类为准（由 lib/theme.ts initThemeSync 维护）。
 * 监听 class 变化，手动切换 / 系统切换 / 过渡动画期间都能正确响应。
 */
import { useEffect, useState } from "react";

export function useResolvedTheme(): "dark" | "light" {
  const [resolved, setResolved] = useState<"dark" | "light">(() =>
    document.documentElement.classList.contains("dark") ? "dark" : "light",
  );

  useEffect(() => {
    const el = document.documentElement;
    const observer = new MutationObserver(() => {
      setResolved(el.classList.contains("dark") ? "dark" : "light");
    });
    observer.observe(el, { attributes: true, attributeFilter: ["class"] });
    return () => observer.disconnect();
  }, []);

  return resolved;
}

/**
 * 主题外观：跟随系统深浅色，同步到 html.dark 类
 *   - 驱动 index.css 的 .dark token 组（卡片玻璃、菜单等全部自动适配）
 *   - 返回取消函数，供热更新/卸载时清理
 *   - 后续如需手动切换，可在此基础上扩展 data-theme 覆盖逻辑
 */
export function watchSystemTheme(): () => void {
  const mq = window.matchMedia("(prefers-color-scheme: dark)");
  const apply = () => document.documentElement.classList.toggle("dark", mq.matches);
  apply();
  mq.addEventListener("change", apply);
  return () => mq.removeEventListener("change", apply);
}

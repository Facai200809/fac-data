/**
 * DotDivider：装饰性分割线 —— 中间一个圆点，两边线条向外逐渐变淡。
 * 颜色跟随 muted-foreground（40% 透明度），深浅主题自动适配。
 */
import type { ComponentProps } from "react";
import { cn } from "@/lib/utils";

export function DotDivider({ className, ...props }: ComponentProps<"div">) {
  return (
    <div aria-hidden className={cn("flex w-full items-center", className)} {...props}>
      <span className="h-px flex-1 bg-gradient-to-r from-transparent to-muted-foreground/40" />
      <span className="mx-2 size-1 shrink-0 rounded-full bg-muted-foreground/40" />
      <span className="h-px flex-1 bg-gradient-to-l from-transparent to-muted-foreground/40" />
    </div>
  );
}

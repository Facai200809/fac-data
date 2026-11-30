/**
 * DashboardTree：aside 仪表板模式的树（项目分组）。
 * 最小占位：仪表板实体尚无后端支撑，条目为空；实体落地后接入对应 store。
 */
import { ChartPieIcon } from "lucide-react";
import { useMemo } from "react";
import { TreeSidebar } from "@/components/tree-sidebar";
import { useChatStore } from "@/stores/chat";

export function DashboardTree({ className }: { className?: string }) {
  const projects = useChatStore((s) => s.projects);
  const groups = useMemo(
    () => projects.map((p) => ({ id: p.id, name: p.name })),
    [projects],
  );

  return (
    <TreeSidebar
      title="仪表板"
      groups={groups}
      items={[]}
      activeItemId={null}
      onSelectItem={() => {}}
      itemIcon={ChartPieIcon}
      className={className}
    />
  );
}

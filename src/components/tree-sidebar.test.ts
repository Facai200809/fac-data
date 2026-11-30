/**
 * TreeSidebar 纯函数测试：buildRows 的两层行序与分组计数。
 */
import { describe, expect, it } from "vitest";

import { buildRows, type TreeGroup, type TreeItem } from "@/components/tree-sidebar";

const groups: TreeGroup[] = [
  { id: "p1", name: "项目一" },
  { id: "p2", name: "项目二" },
];

const items: TreeItem[] = [
  { id: "a", groupId: "p1", name: "条目 A" },
  { id: "b", groupId: "p2", name: "条目 B", hint: "3 行" },
];

describe("buildRows", () => {
  it("生成 group → item 两层行序，depth 与 parentId 正确", () => {
    const rows = buildRows(groups, items);
    expect(rows.map((r) => [r.kind, r.id, r.depth, r.parentId])).toEqual([
      ["group", "p1", 0, null],
      ["item", "a", 1, "p1"],
      ["group", "p2", 0, null],
      ["item", "b", 1, "p2"],
    ]);
  });

  it("group 行携带条目计数，item 行透传 hint", () => {
    const rows = buildRows(groups, items);
    expect(rows[0].count).toBe(1);
    expect(rows[2].count).toBe(1);
    expect(rows[3].hint).toBe("3 行");
  });

  it("无条目的分组保留且 count 为 0", () => {
    const rows = buildRows([{ id: "p3", name: "空项目" }], items);
    expect(rows).toHaveLength(1);
    expect(rows[0].count).toBe(0);
  });
});

/**
 * lib/artifact 测试：filename → MIME 映射契约（blob 构造与 jit-viewer 类型识别依赖）。
 */
import { describe, expect, it } from "vitest";

import { mimeByFilename } from "@/lib/artifact";

describe("mimeByFilename", () => {
  it("常规产物后缀映射", () => {
    expect(mimeByFilename("report.md")).toBe("text/markdown");
    expect(mimeByFilename("dashboard.html")).toBe("text/html");
    expect(mimeByFilename("data.csv")).toBe("text/csv");
    expect(mimeByFilename("chart.json")).toBe("application/json");
    expect(mimeByFilename("note.txt")).toBe("text/plain");
    expect(mimeByFilename("doc.pdf")).toBe("application/pdf");
  });

  it("大小写不敏感且取最后一个后缀", () => {
    expect(mimeByFilename("a.b.CSV")).toBe("text/csv");
    expect(mimeByFilename("我的报告.MD")).toBe("text/markdown");
  });

  it("未知后缀回退 text/plain", () => {
    expect(mimeByFilename("noext")).toBe("text/plain");
    expect(mimeByFilename("weird.xyz")).toBe("text/plain");
  });
});

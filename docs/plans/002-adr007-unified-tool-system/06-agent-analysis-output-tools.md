# 步骤 06：agent 工具——分析组（2 工具）与产物组（save_artifact）

> 文件：`src-tauri/src/agent/tools/analysis_tools.rs`（新建）、`src-tauri/src/agent/tools/output_tools.rs`（新建）
> 依赖：[步骤 01](./01-shared-tool-abstraction.md)、[步骤 02](./02-data-parse.md)、[步骤 04](./04-analysis-capability.md)
> 并行性：与[步骤 05](./05-agent-data-tools.md)无相互依赖，可并行开发

---

## 目标

分析组：`describe_stats` / `gen_chart_config`——在工具层组装 data（读数 + schema）与 analysis（统计/图表）两侧 API。产物组：`save_artifact`——把 AI 产物落盘 workspace 约定目录并回传 ArtifactRef。

---

## 模块结构

```
src-tauri/src/agent/tools/
├── analysis_tools.rs   ← 新建：describe_stats / gen_chart_config
└── output_tools.rs     ← 新建：save_artifact
```

---

## 核心定义

### agent/tools/analysis_tools.rs

```rust
/// describe_stats 入参
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DescribeStatsArgs {
    source_id: String,
    /// 指定列名子集；缺省 = 全部列
    #[serde(default)]
    columns: Vec<String>,
}

pub struct DescribeStatsTool;
// execute：
//   rows = data::read_rows(&ctx.workspace, &a.source_id)?
//   schemas = data::schema::inspect(&rows)
//   descs: Vec<analysis::describe::ColumnDesc> =
//       schemas.filter(按 a.columns 子集).map(|s| ColumnDesc { name, ty: s.ty 小写字符串 })   // 类型镜像转换
//   stats = analysis::describe(&descs, &rows)?
//   text = serde_json::to_string(&stats)

/// gen_chart_config 入参（ChartSpec 直接复用 analysis 的 Deserialize 结构）
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GenChartConfigArgs {
    source_id: String,
    spec: analysis::chart::ChartSpec,
}

pub struct GenChartConfigTool;
// execute：read_rows → analysis::gen_chart_config(&a.spec, &rows) → text
```

### agent/tools/output_tools.rs

```rust
/// save_artifact 入参
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SaveArtifactArgs {
    /// 落盘文件名（仅文件名，禁含路径分隔符与 `..`）
    filename: String,
    /// 文件全文内容
    content: String,
    /// 产物类型（report / dashboard / chart / data），默认 report
    #[serde(default = "default_kind")]
    kind: String,
}

pub struct SaveArtifactTool;
// execute：
//   1. 校验 filename：不含 '/' '\\'、不为 ".."、非空 → 否则 InvalidArgs
//   2. dir = shared::workspace::outputs_dir(&ctx.workspace)；不存在则 ensure_outputs_dir（复用 ADR-006 交付物）
//   3. std::fs::write(dir.join(filename), content) → Io 错误经 From 直传
//   4. ToolOutput { text: 落盘确认（含相对路径与字节数）,
//                   artifacts: vec![ArtifactRef { path: ".facadata/outputs/<filename>", kind }] }
```

---

## 调用关系

```
DescribeStatsTool
   ├─▶ data::read_rows ──▶ data::schema::inspect          （data 侧）
   ├─▶ 类型镜像：ColumnSchema → analysis::ColumnDesc        （工具层搬运，同层禁互依的解法）
   └─▶ analysis::describe ──▶ Vec<ColumnStats>

GenChartConfigTool
   ├─▶ data::read_rows
   └─▶ analysis::gen_chart_config ──▶ Value

SaveArtifactTool
   └─▶ shared::workspace::outputs_dir / ensure_outputs_dir ──▶ std::fs::write
       ──▶ ToolOutput.artifacts = [ArtifactRef]
```

---

## 设计要点

1. **分析工具是 data×analysis 的合法汇合点**：同层禁互依，唯一合法的协作调度方是 agent（架构分层约定）——分析组工具正是这个调度点，读数与统计在工具层一次调用内完成，模型无感。
2. **save_artifact 限定 outputs 目录**：产物只允许写入 `.facadata/outputs/`（ADR-006 约定），filename 白名单校验拒绝任何路径成分——与 data::resolve 同属「路径收口」纪律，workspace 其余区域（用户数据文件）工具不可写。
3. **复用 ADR-006 交付物**：outputs 目录路径与创建直接复用 `shared::workspace::{outputs_dir, ensure_outputs_dir}`，不另造目录约定。
4. **ChartSpec 直接复用 analysis 类型做工具入参**：`serde Deserialize` 已具备，工具层不再镜像一份入参结构（与 DescribeStatsArgs 的差异：统计入参含 columns 过滤语义，属工具层职责，故自定义；spec 本身无工具层加工，直接透传）。
5. **产物输出随 workspace 同批落地（ADR-007 首包范围原文）**：ADR-006 workspace 已就绪，故产物组在本计划交付真实现而非骨架；报告/看板的富内容生成依赖模型能力，工具只负责落盘与引用回传。

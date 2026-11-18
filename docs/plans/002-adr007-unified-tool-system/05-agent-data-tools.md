# 步骤 05：agent 工具——数据接入组（4 工具）

> 文件：`src-tauri/src/agent/tools/mod.rs`（新建）、`src-tauri/src/agent/tools/data_tools.rs`（新建）
> 依赖：[步骤 01](./01-shared-tool-abstraction.md)（Tool 抽象）、[步骤 03](./03-data-query.md)（data 查询 API）

---

## 目标

把 data 模块能力包装为 4 个统一 `Tool`：`list_datasources` / `inspect_schema` / `preview_data` / `query_data`。工具是薄包装：schema 声明 + 入参反序列化 + 调 data API + 结果 JSON 化。

---

## 模块结构

```
src-tauri/src/agent/tools/
├── mod.rs          ← 新建：工具组装入口 + 各工具模块登记
└── data_tools.rs   ← 新建：4 个工具类型
```

---

## 核心定义

### agent/tools/data_tools.rs

每个工具一个零字段单元结构体，实现 `shared::tool::Tool`。统一模式：

```rust
use async_trait::async_trait;
use serde::Deserialize;
use serde_json::Value;
use crate::shared::error::AppError;
use crate::shared::tool::{Tool, ToolContext, ToolDesc, ToolOutput};
use crate::data;

/// 工具入参：serde 从模型给出的 JSON 反序列化（camelCase，与 schema 一致）
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InspectSchemaArgs { source_id: String }

pub struct InspectSchemaTool;

#[async_trait]
impl Tool for InspectSchemaTool {
    fn desc(&self) -> &ToolDesc { /* 返回静态 ToolDesc（懒构造或 OnceLock），parameters 为 JSON Schema 字面量 */ }
    async fn execute(&self, ctx: &ToolContext, args: Value) -> Result<ToolOutput, AppError> {
        let a: InspectSchemaArgs = serde_json::from_value(args)
            .map_err(|e| AppError::InvalidArgs(format!("inspect_schema 入参错误: {e}")))?;
        let rows = data::read_rows(&ctx.workspace, &a.source_id)?;
        let columns = data::schema::inspect(&rows);
        // text = serde_json::to_string(&columns)
        /* ... */
    }
}
```

### 四工具清单与 schema 要点

| 工具 | 入参（JSON Schema） | 底层调用 | 输出 text |
|------|--------------------|----------|-----------|
| `list_datasources` | `{}` | `data::scan_workspace` | DataSource 数组 JSON |
| `inspect_schema` | `source_id` | `read_rows` + `schema::inspect` | ColumnSchema 数组 JSON |
| `preview_data` | `source_id`, `limit`（默认 20，≤100） | `read_rows` + `query::preview` | QueryResult JSON |
| `query_data` | `source_id`, `filters[]`（column/op/value）, `order_by?`, `limit`（默认 50，≤1000）, `offset` | `read_rows` + `query::query` | QueryResult JSON |

### agent/tools/mod.rs

```rust
/// builtin 工具组装入口：按场景返回工具列表（registry 调用，见步骤 07）
pub mod data_tools;
pub mod analysis_tools;   // 步骤 06
pub mod output_tools;     // 步骤 06
pub mod ack_tools;        // 步骤 07（骨架，不进场景装配）

use std::sync::Arc;
use crate::agent::registry::Scene;
use crate::shared::tool::Tool;

/// 场景 → builtin 工具子集（ADR-007：问数=数据+分析；看板/报表=追加产物）
pub fn builtin_tools(scene: Scene) -> Vec<Arc<dyn Tool>> { /* ... */ }
```

> 注：`builtin_tools` 引用 `registry::Scene`，本步骤先以占位场景参数落地（或场景枚举提前在本文件定义、步骤 07 归位），以步骤 07 文件为准做最终归位。

---

## 调用关系

```
（步骤 07）ToolRegistry
   │ execute(name, args, ctx)
   ▼
ListDatasourcesTool ──▶ data::scan_workspace
InspectSchemaTool   ──▶ data::read_rows ─▶ data::schema::inspect
PreviewDataTool     ──▶ data::read_rows ─▶ data::query::preview
QueryDataTool       ──▶ data::read_rows ─▶ data::query::query
   （工具只 import data 的 pub use 面，不触及内部子模块路径——coding-rule §2）
```

---

## 设计要点

1. **工具零业务逻辑**：所有数据能力都在 data 公开 API；工具层只做「schema 声明 + 入参校验 + 结果序列化」。这保证工具脱离循环可单测（ADR-007 正面后果），也保证 agent 模块不出现 calamine/csv 引用（领域红线 §1 检测项继续成立）。
2. **入参反序列化失败 → InvalidArgs**：模型给出的参数可能不合 schema（genai 不强制校验），统一归 `InvalidArgs` 并附原始错误——循环层会把错误文本回传模型自纠（ADR-008 设计）。
3. **desc 用静态字面量**：4 个工具的 JSON Schema 直接写成 `serde_json::json!` 字面量常量，schema 即文档（ADR-007 负面后果缓解：声明成本一次性）；描述文本用中文写清参数语义与默认值。
4. **limit 默认值在 data API 与 schema 描述双写但语义同源**：schema 文本注明「默认 50 / 上限 1000」，data::QueryPlan 的 serde default 提供同一默认——两处常量在实现期用同一 `const` 引用，杜绝漂移。

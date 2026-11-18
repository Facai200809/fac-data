# 步骤 03：data 模块最小能力 B——结构化查询与 preview

> 文件：`src-tauri/src/data/query.rs`（新建）、`src-tauri/src/data/mod.rs`
> 依赖：[步骤 02](./02-data-parse.md)（Row / ColumnType）

---

## 目标

在统一行表示上提供结构化查询（过滤 / 排序 / 分页）与采样预览——支撑数据接入组工具的「数据采样 / 查询」能力。首包为纯内存结构化查询，不涉及 SQL。

---

## 模块结构

```
src-tauri/src/data/
├── mod.rs      ← 扩展：导出 query 公开 API
└── query.rs    ← 新建
```

---

## 核心定义

### data/query.rs

```rust
/// 过滤操作符
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FilterOp { Eq, Ne, Gt, Ge, Lt, Le, Contains }

/// 单个过滤条件
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Filter {
    pub column: String,
    pub op: FilterOp,
    /// 比较目标值（number / string / boolean）
    pub value: serde_json::Value,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderBy {
    pub column: String,
    pub desc: bool,
}

/// 查询计划：结构化条件（非 SQL），由模型经工具入参给出
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryPlan {
    #[serde(default)]
    pub filters: Vec<Filter>,
    pub order_by: Option<OrderBy>,
    /// 返回行数上限（默认 50，最大 1000，超界 → AppError::InvalidArgs）
    #[serde(default = "default_limit")]
    pub limit: usize,
    #[serde(default)]
    pub offset: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryResult {
    /// 结果集列名（保持原表列序）
    pub columns: Vec<String>,
    pub rows: Vec<Row>,
    /// 过滤后总行数（分页前的 matched 数，供模型判断是否需要翻页）
    pub total_matched: u64,
    /// 实际返回行数是否被 limit 截断
    pub truncated: bool,
}

/// 执行查询：filter → order → offset/limit。纯内存，无 IO。
pub fn query(rows: &[Row], plan: &QueryPlan) -> Result<QueryResult, AppError> { /* ... */ }

/// 采样预览：前 limit 行（默认 20，最大 100）。
pub fn preview(rows: &[Row], limit: usize) -> Result<QueryResult, AppError> { /* ... */ }
```

### 比较语义（内部约定）

- **数值比较**（Gt/Ge/Lt/Le + Eq/Ne）：行值与目标值均可转 f64（Integer/Float/数值字符串）则数值比较；
- **字符串比较**：两侧均非数值时按字典序；`Contains` 为子串匹配（大小写敏感）；
- **类型不匹配**：该行视为「不匹配」（不含），不报错——过滤是筛选语义，坏值行静默出局比中断查询更符合数据探索场景；
- **排序列缺失/混合类型**：缺失值排同类型末尾，混合类型按 `null < boolean < number < string` 的固定序，保证排序确定性；
- **未知列名**：filter/order_by 引用不存在的列 → `AppError::InvalidArgs`（模型需明确反馈，静默空结果会误导）。

---

## 调用关系

```
（步骤 05）QueryDataTool / PreviewDataTool
   │ read_rows（步骤 02）──▶ Vec<Row>
   ▼
data::query(rows, plan)
   ├─ filters：逐行逐条件谓词（类型不匹配 → 不含）
   ├─ order_by：稳定排序（固定类型序）
   └─ offset/limit ──▶ QueryResult { rows, total_matched, truncated }
```

---

## 设计要点

1. **纯内存结构化查询而非 SQL**：外部文件（Excel/CSV/JSON）无 SQL 引擎，引入嵌入式 SQL（如 duckdb）超出首包最小闭环；结构化 Filter/OrderBy 已覆盖问数场景的筛选聚合前置需求，且天然规避硬编码 SQL 红线。未来 SQL 工具（外部数据库）走「运行时动态生成豁免」，与本 API 并存。
2. **query/preview 收 `&[Row]` 而非 (workspace, source_id)**：IO（read_rows）与计算（query）分离，data 公开 API 保持纯净可单测；「每次工具调用全量重读文件」是底座期已知取舍（与步骤 02 要点 5 同源），性能优化留待缓存层。
3. **类型不匹配静默出局 vs 未知列报错**：前者是数据质量问题（应继续探索），后者是模型参数错误（必须反馈纠正）——两类错误的处理方向相反，是本步骤最重要的语义决策。
4. **total_matched + truncated 进结果**：让模型不必反复「全量拉取」就能判断数据规模与是否翻页，降低上下文膨胀风险（与 ADR-009 压缩机制呼应）。

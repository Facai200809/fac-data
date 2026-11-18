# 步骤 04：analysis 模块最小能力——描述统计与图表配置生成

> 文件：`src-tauri/src/analysis/mod.rs`、`analysis/describe.rs`（新建）、`analysis/chart.rs`（新建）
> 依赖：[步骤 01](./01-shared-tool-abstraction.md)（仅 AppError；与步骤 02/03 可并行）

---

## 目标

analysis 模块从空壳变为可用：列级描述统计（数值/分类两形态）与图表配置生成（group by 聚合 → 自定义 JSON 配置）——支撑分析组工具。模块保持「只依赖 shared」的叶子约束。

---

## 模块结构

```
src-tauri/src/analysis/
├── mod.rs        ← 扩展：门面导出
├── describe.rs   ← 新建
└── chart.rs      ← 新建
```

---

## 核心定义

### analysis/describe.rs

```rust
/// 输入列描述：由工具层从 data::ColumnSchema 转换而来（analysis 不依赖 data，见设计要点 1）
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnDesc {
    pub name: String,
    /// "text" | "integer" | "float" | "boolean" | "datetime" | "unknown"（data::ColumnType 的小写镜像）
    pub ty: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NumericStats {
    pub mean: f64,
    pub std: f64,       // 样本标准差（n-1）；n<2 时为 0
    pub min: f64,
    pub max: f64,
    pub q1: f64,
    pub median: f64,
    pub q3: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TopValue {
    pub value: serde_json::Value,
    pub count: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoricalStats {
    pub unique: u64,
    /// 频次 top 10（降序，同频按值字典序）
    pub top: Vec<TopValue>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StatKind { Numeric, Categorical }

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnStats {
    pub column: String,
    pub kind: StatKind,
    pub count: u64,       // 非空值计数
    pub missing: u64,     // 空值计数
    pub numeric: Option<NumericStats>,
    pub categorical: Option<CategoricalStats>,
}

/// 描述统计：integer/float 列 → Numeric 形态；其余（text/boolean/datetime/unknown）→ Categorical 形态。
/// rows 为 serde_json 对象行（与 data::Row 同构，见步骤 02 要点 3）。
pub fn describe(columns: &[ColumnDesc], rows: &[serde_json::Map<String, serde_json::Value>])
    -> Result<Vec<ColumnStats>, AppError> { /* ... */ }
```

### analysis/chart.rs

```rust
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChartType { Bar, Line, Pie, Scatter }

/// 聚合方式
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Agg { Sum, Count, Avg, Min, Max }

/// 度量：对某列做某聚合（Count 忽略列值本身，仅计数）
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Measure {
    pub column: String,
    pub agg: Agg,
}

/// 图表规格：维度列 + 度量组（模型从问数意图中归纳）
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChartSpec {
    pub chart_type: ChartType,
    #[serde(default)]
    pub title: String,
    /// 维度列（group by 的键；x 轴 / 类别）
    pub dimension: String,
    pub measures: Vec<Measure>,
    /// 结果组数上限（默认 20，最大 200，按第一个度量降序取 top N）
    #[serde(default = "default_chart_limit")]
    pub limit: usize,
}

/// 图表配置生成：group by 维度列 → 逐度量聚合 → top N → 组装项目自定义配置 JSON。
/// 输出结构（前端图表渲染契约雏形，契约登记见步骤 09）：
/// {
///   "type": "bar", "title": "…",
///   "data": [ { "<维度列>": 值, "<列名>_<agg>": 数值, … }, … ],   // 已聚合的行
///   "encodings": { "x": "<维度列>", "y": ["<列名>_<agg>", …] }
/// }
/// 字段名 `<列名>_<agg>` 由本函数生成（如 `sales_sum`），保证前端零二次计算。
pub fn gen_chart_config(spec: &ChartSpec, rows: &[serde_json::Map<String, serde_json::Value>])
    -> Result<serde_json::Value, AppError> { /* ... */ }
```

---

## 调用关系

```
（步骤 06）DescribeStatsTool / GenChartConfigTool
   │ 工具层组装：data::read_rows + data::schema::inspect
   │            → Vec<ColumnDesc>（data::ColumnType → 小写字符串镜像）
   ▼
analysis::describe(columns, rows) ──▶ Vec<ColumnStats>
analysis::gen_chart_config(spec, rows) ──▶ Value（聚合后配置）
```

---

## 设计要点

1. **同层不互依的落点**：analysis 输入自定义 `ColumnDesc`（类型用小写字符串而非 data::ColumnType），工具层（步骤 06）完成 data → analysis 的类型搬运。避免 analysis → data 同层互依红线，代价仅是一个 6 字段的镜像结构。
2. **两形态统计**：数值列给六数概括 + 均值标准差（描述统计的核心口径）；分类列给 unique + top 10——覆盖「这个字段长什么样」的探索需求。boolean/datetime 归分类形态：前者取值天然有限，后者首包不做日期运算。
3. **gen_chart_config 输出「已聚合的数据 + encodings」**而非仅图表意图：把聚合计算留在 Rust 侧，前端拿到即可渲染，模型只需描述意图（维度/度量/类型）——这是「AI 出看板」链路里模型与渲染职责的最简切分。
4. **聚合字段命名 `<列名>_<agg>` 固定在生成侧**：encodings 引用的字段名与 data 数组键强一致，避免模型自由命名导致前后端对不上；同列同聚合重复时后写覆盖（模型重复指定属参数瑕疵，不致命）。
5. **limit 截断方向 = 第一个度量降序 top N**：图表展示「最大/最重要的 N 组」，超出部分丢弃（非合并 other，首包从简，契约中写明该语义）。

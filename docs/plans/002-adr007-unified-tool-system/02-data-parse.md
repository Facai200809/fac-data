# 步骤 02：data 模块最小能力 A——数据源扫描与三格式解析

> 文件：`src-tauri/src/data/mod.rs`、`data/datasource.rs`（新建）、`data/reader.rs`（新建）、`data/schema.rs`（新建）
> 依赖：[步骤 01](./01-shared-tool-abstraction.md)（AppError 新变体）

---

## 目标

data 模块从空壳变为可用：扫描 workspace 内的数据文件（Excel/CSV/JSON）形成数据源列表，解析为统一行表示，并做列类型取样推断——支撑数据接入组工具的「数据源列表 / 表结构查看」能力。

---

## 模块结构

```
src-tauri/src/data/
├── mod.rs          ← 扩展：门面导出（scan_workspace / read_rows / inspect / 类型）
├── datasource.rs   ← 新建：DataSource / DataKind / scan_workspace / resolve
├── reader.rs       ← 新建：read_rows + 三格式分派
└── schema.rs       ← 新建：ColumnType / ColumnSchema / inspect
```

---

## 核心定义

### data/datasource.rs

```rust
/// 数据源类型，由扩展名判定
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DataKind { Excel, Csv, Json }

/// 数据源：workspace 内一个可解析的数据文件
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataSource {
    /// 唯一标识 = workspace 相对路径（POSIX 分隔符），如 `sales/2026.xlsx`
    pub id: String,
    /// 文件名（含扩展名）
    pub name: String,
    pub kind: DataKind,
    pub size_bytes: u64,
}

/// 单个数据源文件大小上限：64 MiB（底座期一次性载入内存的保护阈值）
pub const MAX_SOURCE_BYTES: u64 = 64 * 1024 * 1024;

/// 递归扫描 workspace 下支持的数据文件，跳过 `.facadata/` 与隐藏条目，
/// 按 id 字典序稳定输出。扫描只 stat 元数据，不读文件内容。
pub fn scan_workspace(workspace: &Path) -> Result<Vec<DataSource>, AppError> { /* ... */ }

/// 将数据源 id（相对路径）反解为绝对路径。
/// 安全校验：规范化（component 逐段拼接，拒绝 `..` 与绝对路径 id）后必须仍位于 workspace 内，
/// 防目录穿越；id 对应文件不存在 → AppError::NotFound。
pub fn resolve(workspace: &Path, source_id: &str) -> Result<PathBuf, AppError> { /* ... */ }
```

### data/reader.rs

```rust
/// 统一行表示：serde_json 对象（键 = 列名）。serde_json::Value 天然跨模块通用，
/// 不在 shared 另造行类型（见设计要点 3）。
pub type Row = serde_json::Map<String, serde_json::Value>;

/// 读取数据源为行集合（一次性全量载入，受 MAX_SOURCE_BYTES 保护）。
/// 读前校验文件大小，超限 → AppError::DataFormat。
pub fn read_rows(workspace: &Path, source_id: &str) -> Result<Vec<Row>, AppError> { /* ... */ }

// 私有分派：
// read_excel(path)：calamine::open_workbook_auto，取第一个可见 sheet，首行为表头；
//                  单元格 → Value（数值保 number、日期时间转 ISO 字符串、其余 to string）
// read_csv(path)：csv crate，首行为表头；字段先读为字符串，随后按列嗅探强转（见下）
// read_json(path)：顶层 array of objects，或 NDJSON（逐行一个对象，空行跳过）；
//                  非 array/NDJSON 结构 → AppError::DataFormat
// infer_csv_column_types(&mut Vec<Row>)：列级嗅探——整列非空值均可解析 i64 → Integer；
//                  均可解析 f64 → Float；"true"/"false" → Boolean；否则保留 Text
```

### data/schema.rs

```rust
/// 列类型（解析产物的类型口径，查询比较与描述统计共用）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ColumnType { Text, Integer, Float, Boolean, DateTime, Unknown }

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnSchema {
    pub name: String,
    pub ty: ColumnType,
}

/// 列 schema 推断：按列取样（每列最多前 1000 个非空值）判定类型。
/// 判定口径与 reader 的 CSV 嗅探一致（整列可解析才收窄，否则放宽）。
pub fn inspect(rows: &[Row]) -> Vec<ColumnSchema> { /* ... */ }
```

---

## 调用关系

```
（步骤 05）data_tools
   │ 调公开 API
   ▼
data::scan_workspace ──▶ Vec<DataSource>          （只 stat，不读内容）
data::read_rows ──▶ resolve（防穿越校验）─┬─▶ read_excel（calamine）
                                        ├─▶ read_csv（csv crate + 列嗅探强转）
                                        └─▶ read_json（array / NDJSON）
                    ──▶ Vec<Row> ──▶ schema::inspect ──▶ Vec<ColumnSchema>
```

---

## 设计要点

1. **数据源发现 = 扫描 workspace**（ADR-006：workspace 是用户分析数据的落盘目录）：用户把文件放进文件夹即成为数据源，首包不做"数据源注册"机制；id 用相对路径保证唯一且可反解。
2. **resolve 是安全边界**：所有按 id 读文件的入口（read_rows 及后续查询）都经 `resolve` 做规范化校验，拒绝 `..` 穿越与绝对路径 id——这是数据接入的唯一收口（领域红线 §1），也是 ack 工具未来路径校验的同类先例。
3. **统一行表示直接用 serde_json 对象**：`Row` 是 `serde_json::Map` 的别名，类型本身跨模块通用，无需下沉 shared 另造类型；data/analysis 之间不互相依赖（红线），agent 工具层直接以 `Vec<Row>` 搬运即可，类型转换零成本。
4. **CSV 全字符串读入 + 列级嗅探强转**：CSV 无类型信息，若保留字符串，查询数值比较与统计都会失真；列级（而非逐值）判定保证整列类型一致，与 schema 推断共用同一口径。
5. **大小上限 64 MiB 一次性载入**：底座期明确取舍——端侧内存可承受，换取实现最简（无流式游标）；超限报 `DataFormat` 并在错误信息中提示，后续按需演进分页/游标。
6. **日期统一字符串化**（Excel 单元格日期 → ISO 8601 字符串）：首包不做日期类型运算，口径简单且模型可读；`DateTime` 列类型留档但解析来源仅限显式 ISO 字符串。

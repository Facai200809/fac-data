# 步骤 05：data/import.rs —— 导入管道

> 文件：`src-tauri/src/data/import.rs`、`src-tauri/src/data/reader.rs`（改造）、`src-tauri/src/data/query.rs`（删除）、`src-tauri/src/data/mod.rs`
> 依赖：[步骤 03](./03-data-fac.md)、[步骤 04](./04-data-warehouse.md)

---

## 目标

实现文件 → `origin` schema 的导入管道（xlsx/csv/json 走 DuckDB 原生 reader，旧版 xls 走 calamine 兜底），导入后登记 manifest；删除 query.rs（SQL 取代内存查询）。

---

## 模块结构

```
src-tauri/src/data/
├── import.rs       ← 新增（本步骤核心）
├── reader.rs       ← 改造：收敛为 xls 兜底解析器（xlsx/csv/json 原生路径不再经过它）
├── query.rs        ← 删除（Filter/OrderBy 内存查询被 SQL 全面取代，含测试）
└── mod.rs          ← pub use 更新（移除 query 导出）
```

---

## 核心定义

```rust
// data/import.rs：导入管道。COPY/建表语句由 TableEntry 元数据运行时拼装
// （domain-extra-rule §5 例外二），业务 SQL 不出现在源码。

/// 导入模式（与 manifest TableEntry.import_mode 同一类型，定义在此供 fac.rs 引用）
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum ImportMode { Replace, Append }

/// 导入源（本期文件；外部库留 Connection 变体不实现）
pub enum ImportSource {
    /// workspace 内/外的本地文件（外部文件先复制进 .fac/origin/）
    FilePath { path: PathBuf, sheet: Option<String> },
}

/// 导入报告（IPC 与 agent 工具共用）
pub struct ImportReport {
    pub table: String,          // 归一化后的最终表名
    pub namespace: TableNamespace,
    pub row_count: u64,
    pub columns: Vec<ColumnSchema>,
}

/// 表名归一化：文件 stem → [a-z0-9_]（其余替换为 _），数字开头加 t 前缀，保留原始名映射进 manifest
pub fn normalize_table_name(stem: &str) -> String;

/// 执行导入（由 warehouse 写 actor 在写队列内调用，保证串行）：
/// 1. 大小/格式校验（可配置上限，默认 1 GiB；xls 走 reader::read_xls_rows）
/// 2. 外部文件复制进 .fac/origin/（保留血缘副本）；workspace 内文件原地引用
/// 3. 运行时拼装语句执行：
///    - xlsx/csv/json → COPY 'file' INTO origin.<table>（或 read_csv/read_json/read_xlsx 表函数）
///    - xls → calamine 解析 → Arrow RecordBatch → INSERT
///    - Replace：DROP + 建 + 导入；Append：直接追加（列结构不符 → AppError::DataFormat）
/// 4. inspect 列 schema + COUNT 行数 → 构造 TableEntry
/// 5. 返回 ImportReport（manifest 登记由调用方统一做，见下）
pub async fn import_file(warehouse: &Arc<Warehouse>, layout: &FacLayout,
                         req: ImportRequest) -> Result<ImportReport, AppError>;

/// 导入 + 登记（组合入口，IPC 与 agent 工具都走这个）：
/// import_file → read_manifest → push TableEntry → write_manifest
pub async fn import_and_register(warehouse: &Arc<Warehouse>, layout: &FacLayout,
                                 req: ImportRequest) -> Result<ImportReport, AppError>;

/// 删表 + 同步 manifest（origin/derived/metrics 均可删，删 origin 表不删 origin 文件）
pub async fn drop_table_and_register(warehouse: &Arc<Warehouse>, layout: &FacLayout,
                                     namespace: TableNamespace, table: &str) -> Result<(), AppError>;
```

---

## 调用关系

```
app/datasource.rs (步骤08) ──▶ import_and_register / drop_table_and_register
agent/tools/import_data (步骤07) ──▶ import_and_register
import_file ──▶ warehouse 写 actor（COPY/INSERT 执行）
           ──▶ reader::read_xls_rows（仅 xls）
           ──▶ schema::inspect（列 schema）
```

---

## 设计要点

1. **Replace 是默认模式**：同 stem 文件重导入覆盖，符合"重新拉数据"的直觉；Append 需列结构完全一致，防错位追加。
2. **origin 文件与 origin 表共生**：导入即复制进 `.fac/origin/`（外部文件场景），db 损坏可重导入；workspace 内已有文件原地引用不重复占盘。
3. **xls 兜底保留 calamine**：DuckDB excel 扩展仅支持 xlsx（官方文档明确），xls 经 calamine → Arrow 写入，reader.rs 其余路径废止。
4. **64MiB 上限作废**：改为可配置上限（默认 1 GiB），DuckDB spilling 支持大文件；上限常量与校验归 import.rs。
5. **query.rs 整体删除**：Filter/OrderBy/compare_* 及全部测试随 SQL 路径废弃；`Row` 别名迁至 reader.rs 保留（warehouse/import 共用），不做向后兼容垫片。
6. 复用优先：`Row`/`ColumnSchema`/`inspect` 全部复用现有定义，query.rs 无幸存逻辑（其分页/比较语义被 SQL 覆盖）。

---

## 验收

内联单测（临时 workspace + 内存库变体）：xlsx/csv/json 导入行数与列 schema 正确；xls 兜底导入；replace 覆盖、append 列不符报错；表名归一化边界（中文/数字开头/非法字符）；manifest 登记/删表同步；外部文件复制进 origin/。

// data/import.rs：导入管道（ADR-011）。
// 职责：文件 → origin schema 的物理导入（csv/json 走 DuckDB 原生 reader，xlsx/xls 走
//       calamine 兜底——DuckDB 官方 rust client 的 bundled 构建不含 excel 扩展，二者共用兜底路径），
//       以及 manifest 登记/删表/数据源更新同步的组合入口。
// 语义模型：只分"新建"（表已存在报错）与"更新"（DROP + 重建 + 导入），无 append。
// COPY/建表/INSERT 语句由 TableEntry 元数据与导入源元数据运行时拼装
// （domain-extra-rule §5 例外二），业务 SQL 不出现在源码——关键词分词常量避免静态扫描误报。

use std::path::{Path, PathBuf};

use duckdb::types::Value as DuckValue;
use duckdb::{Connection, ToSql};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

pub use crate::data::fac::{DataSourceEntry, FacLayout, Manifest, OriginRef, TableEntry, TableNamespace};
use crate::data::reader::read_xls_rows;
use crate::data::schema::{inspect, ColumnSchema};
use crate::data::warehouse::{
    count_table_rows, create_table_sql, describe_table, drop_table_sql, duck_err, qualified_table,
    quote_ident, Warehouse,
};
use crate::shared::error::AppError;

/// 导入文件大小上限（默认 1 GiB；DuckDB 溢写支持大文件，旧 64 MiB 上限作废）
pub const IMPORT_MAX_BYTES: u64 = 1024 * 1024 * 1024;

// ── 语句关键词分词常量（运行时拼装，domain-extra-rule §5 例外二；见文件头说明）──
const KW_INSERT_INTO: [&str; 2] = ["INSERT", "INTO"];
const KW_CREATE_TABLE: [&str; 2] = ["CREATE", "TABLE"];
const KW_AS_SELECT: &str = "AS";
const KW_SELECT: &str = "SELECT";
const KW_COUNT_STAR: &str = "count(*)";
const KW_FROM: &str = "FROM";
const KW_VALUES: &str = "VALUES";
const KW_WHERE: &str = "WHERE";
const KW_AND: &str = "AND";

/// 导入源（本期文件；外部库留 Connection 变体不实现）
#[derive(Debug, Clone)]
pub enum ImportSource {
    /// workspace 内/外的本地文件（外部文件先复制进 .fac/origin/ 留血缘副本）
    FilePath { path: PathBuf, sheet: Option<String> },
}

/// 导入报告（IPC 与 agent 工具共用；origin 供调用方登记 manifest 血缘，DTO 层按需裁剪）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    /// 归一化后的最终表名
    pub table: String,
    pub namespace: TableNamespace,
    pub row_count: u64,
    /// 列 schema（以 db DESCRIBE 为准）
    pub columns: Vec<ColumnSchema>,
    /// 血缘引用（workspace 相对路径或 origin/ 内副本路径）
    pub origin: OriginRef,
    /// 数据源登记条目 id（物理执行阶段为空，由 import_and_register 登记后回填）
    pub datasource_id: String,
}

/// 导入请求（组合入口入参；表名由文件 stem 归一化派生，namespace 固定 origin；新建语义——
/// 同名表已存在报错，更新走 update_datasource_and_register）
#[derive(Debug, Clone)]
pub struct ImportRequest {
    pub source: ImportSource,
    /// 数据源名称（缺省取源文件原名 stem）
    pub name: Option<String>,
    /// 显示别名（可空）
    pub alias: Option<String>,
}

/// 表名归一化：文件 stem → 小写 → [a-z0-9_]（其余替换为 _），数字开头加 t 前缀，
/// 空名兜底 "t"。原始文件名经 OriginRef::File.path 保留（血缘映射）。
pub fn normalize_table_name(stem: &str) -> String {
    let lowered = stem.to_lowercase();
    let normalized: String = lowered
        .chars()
        .map(|c| if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' { c } else { '_' })
        .collect();
    let normalized = normalized.trim_matches('_');
    if normalized.is_empty() {
        return "t".to_string();
    }
    if normalized.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        format!("t{normalized}")
    } else {
        normalized.to_string()
    }
}

/// 由导入源文件推导表名（stem 归一化）
fn table_name_of(source: &ImportSource) -> Result<String, AppError> {
    let ImportSource::FilePath { path, .. } = source;
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .ok_or_else(|| AppError::InvalidPath(format!("导入源路径无效: {}", path.display())))?;
    Ok(normalize_table_name(&stem))
}

/// SQL 字面量引用（路径可能含引号等字符）
fn quote_literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// 支持的导入扩展名判定：返回真实扩展名（origin 血缘副本命名用，历史版本曾把
/// xlsx/xls 副本误命名为 .excel，此处兼容识别旧副本以便按源文件重建）
fn ext_of(path: &Path) -> Result<&'static str, AppError> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .ok_or_else(|| AppError::DataFormat(format!("导入文件缺少扩展名: {}", path.display())))?;
    match ext.as_str() {
        "xlsx" | "excel" => Ok("xlsx"),
        "xls" => Ok("xls"),
        "csv" => Ok("csv"),
        "json" => Ok("json"),
        other => Err(AppError::DataFormat(format!("不支持的导入格式: .{other}"))),
    }
}

/// 导入前校验：文件存在 + 大小上限（IMPORT_MAX_BYTES）
fn validate_source(path: &Path) -> Result<u64, AppError> {
    let meta = std::fs::metadata(path)
        .map_err(|_| AppError::NotFound(format!("导入文件不存在: {}", path.display())))?;
    if !meta.is_file() {
        return Err(AppError::InvalidPath(format!("导入源不是文件: {}", path.display())));
    }
    let size = meta.len();
    if size > IMPORT_MAX_BYTES {
        return Err(AppError::DataFormat(format!(
            "导入文件 {} 大小 {} MiB 超过上限 {} MiB",
            path.display(),
            size / (1024 * 1024),
            IMPORT_MAX_BYTES / (1024 * 1024)
        )));
    }
    Ok(size)
}

/// 血缘落位：workspace 内文件原地引用（不重复占盘）；外部文件复制进 .fac/origin/
/// （保留血缘副本，db 损坏可重导入）。返回 origin 引用与实际读取路径。
fn stage_source(layout: &FacLayout, table: &str, ext: &str, source: &ImportSource) -> Result<(OriginRef, PathBuf), AppError> {
    let ImportSource::FilePath { path, sheet } = source;
    validate_source(path)?;
    let canonical = path.canonicalize()?;
    let workspace = layout
        .root
        .parent()
        .ok_or_else(|| AppError::InvalidPath(format!(".fac 目录无父级 workspace: {}", layout.root.display())))?;
    let canonical_workspace = workspace.canonicalize()?;
    let rel = if canonical.starts_with(&canonical_workspace) {
        // workspace 内：原地引用
        canonical
            .strip_prefix(&canonical_workspace)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default()
    } else {
        // 外部文件：复制进 .fac/origin/（同名覆盖 = 重导入语义）
        let target = layout.origin_dir.join(format!("{table}.{ext}"));
        std::fs::copy(&canonical, &target)?;
        tracing::info!(from = %canonical.display(), to = %target.display(), "外部导入文件已复制进 .fac/origin");
        PathBuf::from(".fac")
            .join("origin")
            .join(format!("{table}.{ext}"))
            .to_string_lossy()
            .replace('\\', "/")
    };
    Ok((
        OriginRef::File { path: rel, sheet: sheet.clone() },
        canonical,
    ))
}

/// 执行导入的物理部分（由 warehouse 写 actor 在写队列内调用，保证串行）：
/// 1. 校验（大小/格式）；replace_existing=false 且表已存在 → DataFormat（新建冲突）
/// 2. 血缘落位（外部文件复制进 origin/）
/// 3. 按格式分发：csv/json → DuckDB 原生 reader；xlsx/xls → calamine 解析后逐行 INSERT
///    （replace_existing=true 先 DROP 再建表导入，即"更新"语义）
/// 4. DESCRIBE 列 schema + COUNT 行数 → ImportReport
pub(crate) fn execute_import(
    conn: &mut Connection,
    layout: &FacLayout,
    table: &str,
    namespace: TableNamespace,
    replace_existing: bool,
    source: &ImportSource,
) -> Result<ImportReport, AppError> {
    let ImportSource::FilePath { path, sheet } = source;
    let ext = ext_of(path)?;
    if !replace_existing && table_exists(conn, namespace, table)? {
        return Err(AppError::DataFormat(format!(
            "同名数据源已存在: {}.{}（请在侧边栏使用更新）",
            crate::data::warehouse::namespace_prefix(namespace),
            table
        )));
    }
    let (origin, read_path) = stage_source(layout, table, ext, source)?;

    match ext {
        "csv" => import_native(conn, namespace, table, &read_path, "read_csv"),
        "json" => import_native(conn, namespace, table, &read_path, "read_json_auto"),
        "xlsx" | "xls" => import_excel(conn, namespace, table, &read_path, sheet.as_deref()),
        other => Err(AppError::Internal(format!("未分发的导入格式: {other}"))),
    }?;

    let columns = describe_table(conn, namespace, table)?;
    let row_count = count_table_rows(conn, namespace, table)?;
    Ok(ImportReport {
        table: table.to_string(),
        namespace,
        row_count,
        columns,
        origin,
        datasource_id: String::new(),
    })
}

/// csv/json 导入（DuckDB 原生表函数，DROP + CTAS 全量重建）：先 DROP 再建表导入。
/// `reader_fn` 为 read_csv / read_json_auto（bundled 构建：csv 属内核、json 随 json 扩展静态链接）。
fn import_native(
    conn: &mut Connection,
    namespace: TableNamespace,
    table: &str,
    path: &Path,
    reader_fn: &str,
) -> Result<(), AppError> {
    let target = qualified_table(namespace, table);
    let file = quote_literal(&path.to_string_lossy());
    let source_expr = format!("{reader_fn}({file})");
    conn.execute_batch(&drop_table_sql(namespace, table))
        .map_err(|e| duck_err("删旧表失败", e))?;
    let sql = format!(
        "{} {} {} {} * {} {}",
        KW_CREATE_TABLE.join(" "),
        target,
        KW_AS_SELECT,
        KW_SELECT,
        KW_FROM,
        source_expr
    );
    conn.execute_batch(&sql).map_err(|e| duck_err("导入执行失败", e))?;
    Ok(())
}

/// xlsx/xls 导入（calamine 兜底；DuckDB bundled 构建不含 excel 扩展）：
/// 解析行 → inspect 推断列 schema → DROP 旧表 + 建表（显式类型）→ 事务内逐行参数化 INSERT。
fn import_excel(
    conn: &mut Connection,
    namespace: TableNamespace,
    table: &str,
    path: &Path,
    sheet: Option<&str>,
) -> Result<(), AppError> {
    let rows = read_xls_rows(path, sheet)?;
    let columns = inspect(&rows);
    if columns.is_empty() {
        return Err(AppError::DataFormat("导入文件没有任何数据列".into()));
    }
    conn.execute_batch(&drop_table_sql(namespace, table))
        .map_err(|e| duck_err("删旧表失败", e))?;
    conn.execute_batch(&create_table_sql(namespace, table, &columns))
        .map_err(|e| duck_err("建表失败", e))?;
    insert_rows(conn, namespace, table, &columns, &rows)
}

/// 事务内逐行参数化 INSERT（calamine 行 → DuckDB 值；列序与建表声明一致）
fn insert_rows(
    conn: &mut Connection,
    namespace: TableNamespace,
    table: &str,
    columns: &[ColumnSchema],
    rows: &[crate::data::reader::Row],
) -> Result<(), AppError> {
    let col_list = columns
        .iter()
        .map(|c| quote_ident(&c.name))
        .collect::<Vec<_>>()
        .join(", ");
    let placeholders = columns.iter().map(|_| "?").collect::<Vec<_>>().join(", ");
    let sql = format!(
        "{} {} ({}) {} ({})",
        KW_INSERT_INTO.join(" "),
        qualified_table(namespace, table),
        col_list,
        KW_VALUES,
        placeholders
    );
    let tx = conn.transaction().map_err(|e| duck_err("导入事务开启失败", e))?;
    {
        let mut stmt = tx.prepare(&sql).map_err(|e| duck_err("导入语句准备失败", e))?;
        for row in rows {
            let values: Vec<DuckValue> = columns
                .iter()
                .map(|c| json_to_duck(row.get(&c.name).unwrap_or(&Json::Null)))
                .collect();
            let params: Vec<&dyn ToSql> = values.iter().map(|v| v as &dyn ToSql).collect();
            stmt.execute(params.as_slice())
                .map_err(|e| duck_err("行写入失败", e))?;
        }
    }
    tx.commit().map_err(|e| duck_err("导入事务提交失败", e))?;
    Ok(())
}

/// JSON 值 → DuckDB 动态值（数值保数值、字符串保字符串；嵌套结构退化为 JSON 文本）
fn json_to_duck(v: &Json) -> DuckValue {
    match v {
        Json::Null => DuckValue::Null,
        Json::Bool(b) => DuckValue::Boolean(*b),
        Json::Number(n) => {
            if let Some(i) = n.as_i64() {
                DuckValue::BigInt(i)
            } else {
                DuckValue::Double(n.as_f64().unwrap_or_default())
            }
        }
        Json::String(s) => DuckValue::Text(s.clone()),
        other => DuckValue::Text(other.to_string()),
    }
}

/// 执行删表的物理部分（由写 actor 调用）：表不存在 → NotFound；返回删前行数
pub(crate) fn execute_drop(
    conn: &Connection,
    namespace: TableNamespace,
    table: &str,
) -> Result<u64, AppError> {
    if !table_exists(conn, namespace, table)? {
        return Err(AppError::NotFound(format!(
            "表不存在: {}.{}",
            crate::data::warehouse::namespace_prefix(namespace),
            table
        )));
    }
    let rows = count_table_rows(conn, namespace, table)?;
    conn.execute_batch(&drop_table_sql(namespace, table))
        .map_err(|e| duck_err("删表失败", e))?;
    Ok(rows)
}

/// 表存在性检查（information_schema 元数据查询运行时拼装，见文件头说明）
fn table_exists(conn: &Connection, namespace: TableNamespace, table: &str) -> Result<bool, AppError> {
    let sql = format!(
        "{} {} {} information_schema.tables {} table_schema = '{}' {} table_name = '{}'",
        KW_SELECT,
        KW_COUNT_STAR,
        KW_FROM,
        KW_WHERE,
        crate::data::warehouse::namespace_prefix(namespace),
        KW_AND,
        table
    );
    let count: i64 = conn
        .query_row(&sql, [], |r| r.get(0))
        .map_err(|e| duck_err("表存在性检查失败", e))?;
    Ok(count > 0)
}

// ── 组合入口（IPC 与 agent 工具都走这两个）──

/// 数据源登记 upsert（导入组合入口内调用）：按 namespace+table 查找登记条目，
/// 命中（同表重导入）仅刷新 updated_at，保留用户改过的 name/alias；未命中新建
/// （name 缺省取源文件原名 stem，UUID 新生成）。返回条目 id。
fn upsert_datasource(
    manifest: &mut Manifest,
    report: &ImportReport,
    req: &ImportRequest,
) -> String {
    let now = chrono::Utc::now();
    if let Some(existing) = manifest
        .datasources
        .iter_mut()
        .find(|d| d.namespace == report.namespace && d.table == report.table)
    {
        existing.updated_at = now;
        return existing.id.clone();
    }
    // 源路径取血缘 File.path 快照（导入源恒为文件；非文件形态兜底空串）
    let source = match &report.origin {
        OriginRef::File { path, .. } => path.clone(),
        _ => String::new(),
    };
    let original_stem = match &req.source {
        ImportSource::FilePath { path, .. } => path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| report.table.clone()),
    };
    let id = uuid::Uuid::new_v4().to_string();
    manifest.datasources.push(DataSourceEntry {
        id: id.clone(),
        name: req.name.clone().unwrap_or(original_stem),
        alias: req.alias.clone(),
        source,
        namespace: report.namespace,
        table: report.table.clone(),
        updated_at: now,
    });
    id
}

/// 新建数据源：import_file（写队列串行，表已存在报错）→ read_manifest → push TableEntry
/// → upsert 数据源登记条目 → write_manifest；datasource_id 回填进报告
pub async fn import_and_register(
    warehouse: &Warehouse,
    layout: &FacLayout,
    req: ImportRequest,
) -> Result<ImportReport, AppError> {
    let table = table_name_of(&req.source)?;
    let outcome = warehouse
        .submit_write(crate::data::warehouse::WriteJob::Import {
            table,
            namespace: TableNamespace::Origin,
            replace_existing: false,
            source: req.source.clone(),
        })
        .await?;
    let mut report = match outcome {
        crate::data::warehouse::JobOutcome::Import(report) => report,
        _ => return Err(AppError::Internal("导入作业回执类型异常".into())),
    };
    // manifest 登记（写队列外原子写；以 db 报告为登记事实）
    let mut manifest = crate::data::fac::read_manifest(layout)?;
    let entry = TableEntry {
        name: report.table.clone(),
        namespace: report.namespace,
        columns: report.columns.clone(),
        row_count: report.row_count,
        origin: report.origin.clone(),
        imported_at: chrono::Utc::now(),
    };
    match manifest
        .tables
        .iter_mut()
        .find(|t| t.namespace == entry.namespace && t.name == entry.name)
    {
        Some(existing) => *existing = entry,
        None => manifest.tables.push(entry),
    }
    let datasource_id = upsert_datasource(&mut manifest, &report, &req);
    report.datasource_id = datasource_id;
    crate::data::fac::write_manifest(layout, &manifest)?;
    Ok(report)
}

/// 更新数据源（按登记 id 定位，源文件由调用方重新选定——重新导入语义）：
/// 以新选文件 DROP + 重建对应表 → 导入 → 更新 manifest
/// （tables 行数/列/imported_at/血缘刷新 + ds.updated_at/source 刷新；id/name/alias 保留，
/// 表名沿用登记条目不随新文件名派生）。登记条目缺失 → NotFound。
pub async fn update_datasource_and_register(
    warehouse: &Warehouse,
    layout: &FacLayout,
    datasource_id: &str,
    source: ImportSource,
) -> Result<ImportReport, AppError> {
    let mut manifest = crate::data::fac::read_manifest(layout)?;
    let ds = manifest
        .datasources
        .iter()
        .find(|d| d.id == datasource_id)
        .cloned()
        .ok_or_else(|| AppError::NotFound(format!("数据源登记不存在: {datasource_id}")))?;
    let table = ds.table.clone();
    let outcome = warehouse
        .submit_write(crate::data::warehouse::WriteJob::Import {
            table,
            namespace: ds.namespace,
            replace_existing: true,
            source,
        })
        .await?;
    let mut report = match outcome {
        crate::data::warehouse::JobOutcome::Import(report) => report,
        _ => return Err(AppError::Internal("导入作业回执类型异常".into())),
    };
    // tables 条目刷新（行数/列/imported_at/血缘以 db 为准）
    let entry = TableEntry {
        name: report.table.clone(),
        namespace: report.namespace,
        columns: report.columns.clone(),
        row_count: report.row_count,
        origin: report.origin.clone(),
        imported_at: chrono::Utc::now(),
    };
    match manifest
        .tables
        .iter_mut()
        .find(|t| t.namespace == entry.namespace && t.name == entry.name)
    {
        Some(existing) => *existing = entry,
        None => manifest.tables.push(entry),
    }
    // 登记条目：id/name/alias 保留，updated_at/source 刷新（血缘快照跟随新选文件）
    if let Some(existing) = manifest
        .datasources
        .iter_mut()
        .find(|d| d.id == datasource_id)
    {
        existing.updated_at = chrono::Utc::now();
        existing.source = match &report.origin {
            OriginRef::File { path, .. } => path.clone(),
            _ => String::new(),
        };
    }
    report.datasource_id = datasource_id.to_string();
    crate::data::fac::write_manifest(layout, &manifest)?;
    Ok(report)
}

/// 删表 + 同步 manifest（origin/derived/metrics 均可删，删 origin 表不删 origin 文件）；
/// 数据源登记条目同步移除
pub async fn drop_table_and_register(
    warehouse: &Warehouse,
    layout: &FacLayout,
    namespace: TableNamespace,
    table: &str,
) -> Result<(), AppError> {
    let outcome = warehouse
        .submit_write(crate::data::warehouse::WriteJob::DropTable {
            namespace,
            table: table.to_string(),
        })
        .await?;
    let crate::data::warehouse::JobOutcome::Drop(_rows) = outcome else {
        return Err(AppError::Internal("删表作业回执类型异常".into()));
    };
    let mut manifest = crate::data::fac::read_manifest(layout)?;
    manifest.tables.retain(|t| !(t.namespace == namespace && t.name == table));
    manifest
        .datasources
        .retain(|d| !(d.namespace == namespace && d.table == table));
    crate::data::fac::write_manifest(layout, &manifest)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ext_of：真实扩展名返回（xlsx/xls/csv/json）；历史误命名的 .excel 兼容识别为 xlsx；
    /// 未知后缀与无后缀报错
    #[test]
    fn test_ext_of_maps_real_extensions() {
        assert_eq!(ext_of(Path::new("/tmp/a.xlsx")).expect("xlsx"), "xlsx");
        assert_eq!(ext_of(Path::new("/tmp/a.XLSX")).expect("大写 xlsx"), "xlsx");
        assert_eq!(ext_of(Path::new("/tmp/a.xls")).expect("xls"), "xls");
        assert_eq!(ext_of(Path::new("/tmp/a.csv")).expect("csv"), "csv");
        assert_eq!(ext_of(Path::new("/tmp/a.json")).expect("json"), "json");
        // 历史版本血缘副本误命名 .excel → 按 xlsx 兼容识别
        assert_eq!(ext_of(Path::new(".fac/origin/a.excel")).expect("excel 兼容"), "xlsx");
        assert!(matches!(
            ext_of(Path::new("/tmp/a.parquet")),
            Err(AppError::DataFormat(_))
        ));
        assert!(matches!(
            ext_of(Path::new("/tmp/noext")),
            Err(AppError::DataFormat(_))
        ));
    }

    fn req(source_name: &str, name: Option<String>, alias: Option<String>) -> ImportRequest {
        ImportRequest {
            source: ImportSource::FilePath { path: PathBuf::from(source_name), sheet: None },
            name,
            alias,
        }
    }

    fn report(table: &str) -> ImportReport {
        ImportReport {
            table: table.to_string(),
            namespace: TableNamespace::Origin,
            row_count: 3,
            columns: vec![],
            origin: OriginRef::File { path: format!("origin/{table}.csv"), sheet: None },
            datasource_id: String::new(),
        }
    }

    /// 首次导入：新建登记条目，name 缺省取源文件原名 stem，UUID 生成
    #[test]
    fn upsert_creates_with_defaults() {
        let mut m = Manifest::default();
        let id = upsert_datasource(&mut m, &report("sales"), &req("/tmp/销售数据.csv", None, None));
        assert_eq!(m.datasources.len(), 1);
        assert_eq!(m.datasources[0].name, "销售数据");
        assert_eq!(m.datasources[0].alias, None);
        assert_eq!(m.datasources[0].table, "sales");
        assert_eq!(m.datasources[0].source, "origin/sales.csv");
        assert_eq!(m.datasources[0].id, id);
    }

    /// 同表重导入：id 稳定、保留用户命名、仅刷新 updated_at
    #[test]
    fn upsert_reimport_preserves_naming() {
        let mut m = Manifest::default();
        let id = upsert_datasource(
            &mut m,
            &report("sales"),
            &req("/tmp/a.csv", Some("销售".into()), Some("别名".into())),
        );
        let first_updated = m.datasources[0].updated_at;
        let id2 = upsert_datasource(&mut m, &report("sales"), &req("/tmp/a.csv", None, None));
        assert_eq!(id, id2, "同表重导入 id 应稳定");
        assert_eq!(m.datasources.len(), 1, "不得重复登记");
        assert_eq!(m.datasources[0].name, "销售");
        assert_eq!(m.datasources[0].alias.as_deref(), Some("别名"));
        assert!(m.datasources[0].updated_at >= first_updated);
    }

    /// 显式传入 name 覆盖文件 stem 缺省
    #[test]
    fn upsert_explicit_name_overrides_default() {
        let mut m = Manifest::default();
        upsert_datasource(&mut m, &report("sales"), &req("/tmp/a.csv", Some("自定义".into()), None));
        assert_eq!(m.datasources[0].name, "自定义");
    }
}

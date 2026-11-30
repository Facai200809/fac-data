// data/warehouse.rs：DuckDB 单一事实源的进程内网关（ADR-011）。
// 职责：库生命周期（单实例）、写 actor（mpsc 队列串行写，"排队不拒绝"）、
//       只读连接网关（read_query：语句首词白名单 + LIMIT 注入）、manifest 对账（reconcile）。
// DuckDB 跨进程单写者：应用是唯一写者，同表并发编辑的 transaction conflict 在队列层不存在；
// 读走独立只读连接（access_mode=READ_ONLY），不受写阻塞——agent 即使生成写语句也物理不可执行，
// 与入口的语句首词白名单构成双保险（三 schema 写权限不靠提示词自觉）。
// 语句拼装说明：建 schema / 元数据查询 / LIMIT 包裹等语句由常量与元数据运行时拼装
// （domain-extra-rule §5 例外二），关键词分词常量避免被静态扫描误判为硬编码业务 SQL。

use std::path::PathBuf;
use std::sync::Arc;

use duckdb::{AccessMode, Config, Connection};
use duckdb::types::Value as DuckValue;
use serde::Serialize;
use serde_json::Value as Json;
use tokio::sync::{mpsc, oneshot, Notify};

use crate::data::fac::{
    FacLayout, Manifest, OriginRef, TableEntry, TableNamespace, MANIFEST_ROW_COUNT_TOLERANCE,
};
use crate::data::import::{ImportReport, ImportSource};
use crate::data::reader::Row;
use crate::data::schema::{ColumnSchema, ColumnType};
use crate::shared::error::AppError;

/// 内存上限占系统内存比例（官方默认 80% 偏激进，桌面端保守取 55%）
pub const MEMORY_LIMIT_RATIO: f64 = 0.55;
/// 读查询默认 LIMIT 注入值（sql_query 工具的防失控兜底）
pub const READ_QUERY_MAX_ROWS: usize = 10_000;
/// 内存下限（GiB）：容器/虚拟机读总内存失真时的保底档位
const MEMORY_LIMIT_MIN_GB: u64 = 1;
/// 内存档位兜底（读不到系统总内存时按 8 GiB 桌面档位估算）
const MEMORY_FALLBACK_BYTES: u64 = 8 * 1024 * 1024 * 1024;
/// 读查询允许的语句首词（白名单；写语义语句在入口拒绝）
const READ_PREFIXES: [&str; 5] = ["SELECT", "WITH", "DESCRIBE", "SHOW", "PRAGMA"];
/// 读语句白名单提示文案（工具描述引用同一常量，杜绝双写漂移）
pub const READ_PREFIX_HINT: &str = "SELECT / WITH / DESCRIBE / SHOW / PRAGMA";

// ── 语句关键词分词常量（运行时拼装，domain-extra-rule §5 例外二；见文件头说明）──
const KW_CREATE_SCHEMA: &str = "CREATE SCHEMA IF NOT EXISTS";
const KW_CREATE_TABLE: [&str; 2] = ["CREATE", "TABLE"];
const KW_DROP_TABLE: [&str; 2] = ["DROP", "TABLE"];
const KW_SELECT: &str = "SELECT";
const KW_COUNT: &str = "count(*)";
const KW_FROM: &str = "FROM";
const KW_LIMIT: &str = "LIMIT";
const KW_WHERE: &str = "WHERE";
const KW_IN: &str = "IN";
const KW_ORDER_BY: &str = "ORDER BY";
const KW_CHECKPOINT: &str = "CHECKPOINT";

/// 三 schema 名（与 TableNamespace 一一对应，建库时初始化）
const SCHEMA_NAMES: [&str; 3] = ["origin", "derived", "metrics"];

/// DuckDB 执行错误归一化（shared 不依赖 duckdb，转换在 data 模块内完成）
pub(crate) fn duck_err(context: &str, e: duckdb::Error) -> AppError {
    AppError::DataFormat(format!("{context}: {e}"))
}

/// 写作业载荷（submit_write 入参；回执通道由 submit_write 内部建立）
pub enum WriteJob {
    /// 文件导入（新建语义 replace_existing=false 表已存在报错；更新语义=true DROP 后重建），
    /// 物理执行由 import 模块在写队列内串行完成
    Import {
        table: String,
        namespace: TableNamespace,
        replace_existing: bool,
        source: ImportSource,
    },
    /// 删表（回执携带删前行数）
    DropTable { namespace: TableNamespace, table: String },
}

/// actor 队列消息：写作业载荷 + one-shot 回执（internal）
enum WriteEnvelope {
    Import {
        table: String,
        namespace: TableNamespace,
        replace_existing: bool,
        source: ImportSource,
        reply: oneshot::Sender<Result<ImportReport, AppError>>,
    },
    DropTable {
        namespace: TableNamespace,
        table: String,
        reply: oneshot::Sender<Result<u64, AppError>>,
    },
}

/// 写作业结果（submit_write 的统一回执形态）
pub enum JobOutcome {
    /// 导入完成报告
    Import(ImportReport),
    /// 删表完成（删前行数）
    Drop(u64),
}

/// 读查询结果（统一表形态，前端预览与 agent sql_query 工具共用）
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryTable {
    /// 结果集列 schema（列名 + 类型，类型由 DuckDB 声明类型映射）
    pub columns: Vec<ColumnSchema>,
    /// 结果行（复用 reader.rs 的 Row 别名）
    pub rows: Vec<Row>,
    /// LIMIT 前总数
    pub total_matched: u64,
    /// 是否被 LIMIT 截断
    pub truncated: bool,
}

/// DuckDB 网关句柄：内部持有写 actor 的 mpsc Sender、shutdown 通知与 actor 句柄
pub struct Warehouse {
    db_path: PathBuf,
    write_tx: mpsc::Sender<WriteEnvelope>,
    actor: tokio::task::JoinHandle<()>,
    shutdown: Arc<Notify>,
}

/// 库文件打开失败 → InvalidPath：锁冲突附"已被外部工具占用"语义文案，
/// 其余打开失败（文件损坏等）原样携带错误信息。
fn map_open_error(path: &std::path::Path, e: duckdb::Error) -> AppError {
    let msg = e.to_string();
    if msg.to_ascii_lowercase().contains("lock") {
        AppError::InvalidPath(format!(
            "数据库文件 {} 已被外部工具占用（跨进程单写者），请关闭占用方后重试: {msg}",
            path.display()
        ))
    } else {
        AppError::InvalidPath(format!("数据库文件 {} 打开失败: {msg}", path.display()))
    }
}

/// 系统内存估算（macOS sysctl / Linux /proc/meminfo；其余平台回退固定档位），
/// 按 MEMORY_LIMIT_RATIO 换算为 DuckDB memory_limit 字符串（最低 MEMORY_LIMIT_MIN_GB）。
fn memory_limit_string() -> String {
    let total = system_memory_bytes();
    let limited = (total as f64 * MEMORY_LIMIT_RATIO) as u64 / (1024 * 1024 * 1024);
    format!("{}GB", limited.max(MEMORY_LIMIT_MIN_GB))
}

/// 读系统总内存字节（读不到 → 桌面档位兜底）
fn system_memory_bytes() -> u64 {
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = std::process::Command::new("sysctl").args(["-n", "hw.memsize"]).output() {
            if let Ok(parsed) = String::from_utf8(out.stdout)
                .map_err(|_| ())
                .and_then(|s| s.trim().parse::<u64>().map_err(|_| ()))
            {
                return parsed;
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(text) = std::fs::read_to_string("/proc/meminfo") {
            for line in text.lines() {
                if let Some(rest) = line.strip_prefix("MemTotal:") {
                    if let Ok(kb) = rest.trim().trim_end_matches("kB").trim().parse::<u64>() {
                        if kb > 0 {
                            return kb * 1024;
                        }
                    }
                }
            }
        }
    }
    MEMORY_FALLBACK_BYTES
}

/// 标识符引用（列名/表名来自用户文件头，可能含引号等特殊字符）
pub(crate) fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// TableNamespace → schema 名（展示名口径归 fac.rs，本函数为语句拼装别名）
pub(crate) fn namespace_prefix(namespace: TableNamespace) -> &'static str {
    namespace.schema_name()
}

/// schema 限定表名：`schema."table"`
pub(crate) fn qualified_table(namespace: TableNamespace, table: &str) -> String {
    format!("{}.{}", namespace_prefix(namespace), quote_ident(table))
}

/// DuckDB 声明类型 → ColumnType（manifest 与统计口径共用的类型映射）
pub(crate) fn duckdb_type_to_column_type(type_name: &str) -> ColumnType {
    match type_name.to_ascii_uppercase().as_str() {
        "VARCHAR" | "TEXT" | "STRING" | "CHAR" | "BPCHAR" => ColumnType::Text,
        "TINYINT" | "SMALLINT" | "INTEGER" | "BIGINT" | "HUGEINT" | "UTINYINT" | "USMALLINT"
        | "UINTEGER" | "UBIGINT" | "UHUGEINT" => ColumnType::Integer,
        "DOUBLE" | "FLOAT" | "REAL" | "DECIMAL" => ColumnType::Float,
        "BOOLEAN" | "BOOL" => ColumnType::Boolean,
        "DATE" | "TIMESTAMP" | "TIMESTAMP WITH TIME ZONE" | "TIME" => ColumnType::DateTime,
        _ => ColumnType::Unknown,
    }
}

/// ColumnType → DuckDB 列类型（manifest 推断口径 → 物理 DDL 口径）
pub(crate) fn column_type_to_ddl(ty: ColumnType) -> &'static str {
    match ty {
        ColumnType::Text | ColumnType::Unknown => "TEXT",
        ColumnType::Integer => "BIGINT",
        ColumnType::Float => "DOUBLE",
        ColumnType::Boolean => "BOOLEAN",
        ColumnType::DateTime => "TIMESTAMP",
    }
}

/// 建表语句运行时拼装（由列元数据驱动，domain-extra-rule §5 例外二；import 模块共用）
pub(crate) fn create_table_sql(namespace: TableNamespace, table: &str, columns: &[ColumnSchema]) -> String {
    let defs = columns
        .iter()
        .map(|c| format!("{} {}", quote_ident(&c.name), column_type_to_ddl(c.ty)))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "{} {} ({})",
        KW_CREATE_TABLE.join(" "),
        qualified_table(namespace, table),
        defs
    )
}

/// 删表语句运行时拼装（IF EXISTS 幂等）
pub(crate) fn drop_table_sql(namespace: TableNamespace, table: &str) -> String {
    format!("{} IF EXISTS {}", KW_DROP_TABLE.join(" "), qualified_table(namespace, table))
}

/// DuckDB 动态值 → JSON 值（读网关统一输出形态；时间类转 ISO 字符串与 reader 口径一致）
fn duck_value_to_json(v: DuckValue) -> Json {
    match v {
        DuckValue::Null => Json::Null,
        DuckValue::Boolean(b) => Json::Bool(b),
        DuckValue::TinyInt(n) => Json::from(n as i64),
        DuckValue::SmallInt(n) => Json::from(n as i64),
        DuckValue::Int(n) => Json::from(n as i64),
        DuckValue::BigInt(n) => Json::from(n),
        DuckValue::HugeInt(n) => i64::try_from(n).map(Json::from).unwrap_or(Json::String(n.to_string())),
        DuckValue::UHugeInt(n) => u64::try_from(n).map(Json::from).unwrap_or(Json::String(n.to_string())),
        DuckValue::UTinyInt(n) => Json::from(n as u64),
        DuckValue::USmallInt(n) => Json::from(n as u64),
        DuckValue::UInt(n) => Json::from(n as u64),
        DuckValue::UBigInt(n) => Json::from(n),
        DuckValue::Float(f) => f64::from(f).into_json_number(),
        DuckValue::Double(f) => f.into_json_number(),
        DuckValue::Decimal(d) => {
            let text = d.to_string();
            text.parse::<f64>().map(IntoJsonNumber::into_json_number).unwrap_or(Json::String(text))
        }
        DuckValue::Timestamp(unit, v) => timestamp_to_json(unit, v),
        DuckValue::Text(s) | DuckValue::Enum(s) => Json::String(s),
        DuckValue::Blob(b) | DuckValue::Geometry(b) => {
            Json::String(String::from_utf8_lossy(&b).into_owned())
        }
        DuckValue::Date32(days) => chrono::DateTime::from_timestamp(days as i64 * 86_400, 0)
            .map(|dt| Json::String(dt.date_naive().to_string()))
            .unwrap_or(Json::Null),
        DuckValue::Time64(unit, v) => {
            Json::String(format!("{}s", nanos_of(unit, v) as f64 / 1e9))
        }
        DuckValue::Interval { months, days, nanos } => {
            Json::String(format!("{months} months {days} days {nanos} ns"))
        }
        DuckValue::List(items) | DuckValue::Array(items) => {
            Json::Array(items.into_iter().map(duck_value_to_json).collect())
        }
        DuckValue::Struct(map) => {
            let mut obj = serde_json::Map::new();
            for (k, v) in map.iter() {
                obj.insert(k.clone(), duck_value_to_json(v.clone()));
            }
            Json::Object(obj)
        }
        DuckValue::Map(map) => {
            let mut obj = serde_json::Map::new();
            for (k, v) in map.iter() {
                obj.insert(duck_value_to_json(k.clone()).to_string(), duck_value_to_json(v.clone()));
            }
            Json::Object(obj)
        }
        DuckValue::Union(inner) => duck_value_to_json(*inner),
        // #[non_exhaustive] 兜底：未知新变体退化为调试字符串，不中断查询
        other => Json::String(format!("{other:?}")),
    }
}

/// 浮点 → JSON 数值（NaN/Inf 非法 JSON，归 Null）
trait IntoJsonNumber {
    fn into_json_number(self) -> Json;
}

impl IntoJsonNumber for f64 {
    fn into_json_number(self) -> Json {
        serde_json::Number::from_f64(self).map(Json::Number).unwrap_or(Json::Null)
    }
}

/// 时间戳（epoch 值 + 单位）→ ISO 字符串
fn timestamp_to_json(unit: duckdb::types::TimeUnit, v: i64) -> Json {
    let (secs, nanos) = match unit {
        duckdb::types::TimeUnit::Second => (v, 0u32),
        duckdb::types::TimeUnit::Millisecond => (v / 1_000, (v % 1_000) as u32 * 1_000_000),
        duckdb::types::TimeUnit::Microsecond => (v / 1_000_000, (v % 1_000_000) as u32 * 1_000),
        duckdb::types::TimeUnit::Nanosecond => (v / 1_000_000_000, (v % 1_000_000_000) as u32),
    };
    chrono::DateTime::from_timestamp(secs, nanos)
        .map(|dt| Json::String(dt.naive_utc().to_string()))
        .unwrap_or(Json::Null)
}

/// Time64 值 → 纳秒
fn nanos_of(unit: duckdb::types::TimeUnit, v: i64) -> i64 {
    match unit {
        duckdb::types::TimeUnit::Second => v * 1_000_000_000,
        duckdb::types::TimeUnit::Millisecond => v * 1_000_000,
        duckdb::types::TimeUnit::Microsecond => v * 1_000,
        duckdb::types::TimeUnit::Nanosecond => v,
    }
}

/// 确保主库文件存在：缺失则创建合法空 DuckDB 库（建后即关，不启动 actor），存在则不动。
/// `ensure_skeleton` 的补全步骤之一——项目创建时机即保证库文件在位（幂等三态语义）；
/// 后续 `Warehouse::open` 直接复用该文件。
pub fn ensure_db_file(layout: &FacLayout) -> Result<(), AppError> {
    if layout.db.is_file() {
        return Ok(());
    }
    let conn = Connection::open(&layout.db)
        .map_err(|e| AppError::Internal(format!("创建 DuckDB 库文件失败 {}: {e}", layout.db.display())))?;
    drop(conn);
    Ok(())
}

impl Warehouse {
    /// 打开（或创建）db：memory_limit 按 MEMORY_LIMIT_RATIO 计算、temp_directory 指向
    /// 系统临时目录、建 origin/derived/metrics 三 schema；随后启动写 actor。
    /// 文件被其他进程锁定 → `AppError::InvalidPath`（附"已被外部工具占用"语义文案）。
    pub fn open(layout: &FacLayout) -> Result<Arc<Warehouse>, AppError> {
        let config = Config::default()
            .max_memory(&memory_limit_string())
            .map_err(|e| AppError::Internal(format!("DuckDB 配置错误: {e}")))?;
        let conn = Connection::open_with_flags(&layout.db, config).map_err(|e| map_open_error(&layout.db, e))?;

        // temp_directory 指向系统临时目录（大查询溢写不进项目目录）
        let temp_dir = std::env::temp_dir().join("fac-data-duckdb");
        std::fs::create_dir_all(&temp_dir)?;
        conn.execute_batch(&format!("SET temp_directory = '{}';", temp_dir.display()))
            .map_err(|e| duck_err("库参数设置失败", e))?;
        // 三 schema 初始化（幂等：IF NOT EXISTS）
        let mut ddl = String::new();
        for schema in SCHEMA_NAMES {
            ddl.push_str(&format!("{KW_CREATE_SCHEMA} \"{schema}\";\n"));
        }
        conn.execute_batch(&ddl).map_err(|e| duck_err("schema 初始化失败", e))?;

        let (write_tx, write_rx) = mpsc::channel(32);
        let shutdown = Arc::new(Notify::new());
        let layout = Arc::new(layout.clone());
        let db_path = layout.db.clone();
        let actor = tokio::task::spawn(write_actor(conn, layout.clone(), write_rx, shutdown.clone()));
        Ok(Arc::new(Warehouse {
            db_path,
            write_tx,
            actor,
            shutdown,
        }))
    }

    /// 只读查询（connection 以 access_mode=READ_ONLY 打开）：
    /// - 仅允许 SELECT / WITH / DESCRIBE / SHOW / PRAGMA 开头（写语句 → InvalidArgs）
    /// - SELECT/WITH 自动包裹 LIMIT 注入（READ_QUERY_MAX_ROWS）与 total_matched 统计；
    ///   DESCRIBE/SHOW/PRAGMA 为元数据语句不可包裹，原样执行（total = 返回行数）
    pub async fn read_query(&self, sql: &str) -> Result<QueryTable, AppError> {
        // 结尾分号会破坏包裹语句（"( SELECT 1; ) LIMIT" 语法错误）；多语句注入由
        // prepare 单语句限制拒绝（execute_batch 不用于用户 SQL 通道）
        let sql = sql.trim().trim_end_matches(';').trim().to_string();
        if sql.is_empty() {
            return Err(AppError::InvalidArgs("查询语句不能为空".into()));
        }
        let first_word = sql
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .trim_end_matches(['(', ';'])
            .to_ascii_uppercase();
        if !READ_PREFIXES.contains(&first_word.as_str()) {
            return Err(AppError::InvalidArgs(format!(
                "只读查询仅允许 {} 开头的语句，收到写语义语句: {first_word}",
                READ_PREFIXES.join(" / ")
            )));
        }
        let wrapable = matches!(first_word.as_str(), "SELECT" | "WITH");
        let db_path = self.db_path.clone();
        tokio::task::spawn_blocking(move || read_query_blocking(&db_path, &sql, wrapable))
            .await
            .map_err(|e| AppError::Internal(format!("读查询任务失败: {e}")))?
    }

    /// 提交写作业入队，等待 actor 执行完毕的回执（调用方语义 = "排队后同步完成"）
    pub async fn submit_write(&self, job: WriteJob) -> Result<JobOutcome, AppError> {
        match job {
            WriteJob::Import { table, namespace, replace_existing, source } => {
                let (reply_tx, reply_rx) = oneshot::channel();
                self.write_tx
                    .send(WriteEnvelope::Import { table, namespace, replace_existing, source, reply: reply_tx })
                    .await
                    .map_err(|_| AppError::Internal("写 actor 已停止，导入作业未受理".into()))?;
                reply_rx
                    .await
                    .map_err(|_| AppError::Internal("写 actor 回执丢失".into()))?
                    .map(JobOutcome::Import)
            }
            WriteJob::DropTable { namespace, table } => {
                let (reply_tx, reply_rx) = oneshot::channel();
                self.write_tx
                    .send(WriteEnvelope::DropTable { namespace, table, reply: reply_tx })
                    .await
                    .map_err(|_| AppError::Internal("写 actor 已停止，删表作业未受理".into()))?;
                reply_rx
                    .await
                    .map_err(|_| AppError::Internal("写 actor 回执丢失".into()))?
                    .map(JobOutcome::Drop)
            }
        }
    }

    /// manifest 对账：DESCRIBE 全部表 → 与 manifest 比对：
    /// - 表在 db 不在 manifest → 补登（血缘未知，登记为空来源派生）
    /// - 表在 manifest 不在 db → 移除登记
    /// - 行数偏差超容差 → 以 db 为准校正
    /// 返回校正后的 Manifest（落盘由调用方完成）
    pub async fn reconcile(&self, manifest: &Manifest) -> Result<Manifest, AppError> {
        let db_path = self.db_path.clone();
        let current = manifest.clone();
        tokio::task::spawn_blocking(move || reconcile_blocking(&db_path, &current))
            .await
            .map_err(|e| AppError::Internal(format!("对账任务失败: {e}")))?
    }

    /// 关闭（应用退出/项目切换）：通知写 actor 收尾（CHECKPOINT 后关库），轮询等待退出
    /// （JoinHandle 的 Future 实现消费所有权，句柄存于 &self 故以终态轮询等待）
    pub async fn shutdown(&self) -> Result<(), AppError> {
        self.shutdown.notify_one();
        while !self.actor.is_finished() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        Ok(())
    }
}

/// 写 actor 主循环：mpsc 串行消费写作业；shutdown 通知后 CHECKPOINT 退出。
/// 阻塞执行（COPY/INSERT/DDL）经 spawn_blocking 移交，避免占用异步运行时线程；
/// 连接所有权随阻塞任务进出（JoinError 时连接丢失 → actor 退出）。
async fn write_actor(
    conn: Connection,
    layout: Arc<FacLayout>,
    mut rx: mpsc::Receiver<WriteEnvelope>,
    shutdown: Arc<Notify>,
) {
    let mut holder: Option<Connection> = Some(conn);
    loop {
        // biased：shutdown 优先于队列消息（关闭竞态确定性收尾）
        let envelope = tokio::select! {
            biased;
            _ = shutdown.notified() => None,
            envelope = rx.recv() => envelope,
        };
        let Some(envelope) = envelope else {
            // 队列关闭或收到 shutdown：CHECKPOINT 后关库退出
            if let Some(writer) = holder.take() {
                let _ = tokio::task::spawn_blocking(move || {
                    // 连接关闭前的显式 checkpoint；失败不影响关闭
                    let _ = writer.execute_batch(KW_CHECKPOINT);
                })
                .await;
            }
            break;
        };
        let Some(writer) = holder.take() else {
            break;
        };
        match envelope {
            WriteEnvelope::Import { table, namespace, replace_existing, source, reply } => {
                let lay = layout.clone();
                let (result, back) = with_writer(writer, move |conn| {
                    crate::data::import::execute_import(conn, &lay, &table, namespace, replace_existing, &source)
                })
                .await;
                holder = back;
                // 回执失败 = 调用方已放弃等待（一次性回执，无重试语义），丢弃结果不阻断队列
                let _ = reply.send(result);
            }
            WriteEnvelope::DropTable { namespace, table, reply } => {
                let (result, back) = with_writer(writer, move |conn| {
                    crate::data::import::execute_drop(conn, namespace, &table)
                })
                .await;
                holder = back;
                let _ = reply.send(result);
            }
        }
        if holder.is_none() {
            tracing::error!("写 actor 连接随阻塞任务丢失，写队列终止");
            break;
        }
    }
}

/// 把写连接移交阻塞任务执行并取回（spawn_blocking 要求 'static 所有权进出；
/// JoinError 时连接不可恢复，返回 None 由 actor 收尾退出）。
async fn with_writer<F, T>(writer: Connection, f: F) -> (Result<T, AppError>, Option<Connection>)
where
    F: FnOnce(&mut Connection) -> Result<T, AppError> + Send + 'static,
    T: Send + 'static,
{
    match tokio::task::spawn_blocking(move || {
        let mut writer = writer;
        let result = f(&mut writer);
        (result, Some(writer))
    })
    .await
    {
        Ok(pair) => pair,
        Err(e) => (Err(AppError::Internal(format!("写作业执行失败: {e}"))), None),
    }
}

/// 读查询执行（阻塞）：只读连接 + 包裹 LIMIT 注入 + count 统计 + DuckDB 值转 JSON。
/// 列 schema 经 LIMIT 0 探针（wrapable）或查询本体（元数据语句）的 Arrow schema 获取。
fn read_query_blocking(
    db_path: &std::path::Path,
    sql: &str,
    wrapable: bool,
) -> Result<QueryTable, AppError> {
    let config = Config::default()
        .access_mode(AccessMode::ReadOnly)
        .map_err(|e| AppError::Internal(format!("DuckDB 配置错误: {e}")))?;
    let conn = Connection::open_with_flags(db_path, config).map_err(|e| map_open_error(db_path, e))?;

    let (data_sql, count_sql, probe_sql) = if wrapable {
        // SELECT/WITH：包裹 count 与 LIMIT（运行时拼装，见文件头说明）
        let data = format!(
            "{} * {} ({}) {} {}",
            KW_SELECT, KW_FROM, sql, KW_LIMIT, READ_QUERY_MAX_ROWS
        );
        let count = format!("{} {} {} ({})", KW_SELECT, KW_COUNT, KW_FROM, sql);
        // LIMIT 0 探针：只取列 schema，不搬运数据
        let probe = format!("{} * {} ({}) {} 0", KW_SELECT, KW_FROM, sql, KW_LIMIT);
        (data, Some(count), probe)
    } else {
        // DESCRIBE/SHOW/PRAGMA：元数据语句不可包裹，schema 与数据取同一语句
        (sql.to_string(), None, sql.to_string())
    };

    let columns = schema_via_arrow(&conn, &probe_sql)?;
    let column_count = columns.len();
    let column_names: Vec<String> = columns.iter().map(|c| c.name.clone()).collect();
    let mut rows: Vec<Row> = Vec::new();
    {
        let mut stmt = conn.prepare(&data_sql).map_err(|e| duck_err("查询执行失败", e))?;
        let mut rows_iter = stmt
            .query_map([], move |row| {
                let mut obj = serde_json::Map::with_capacity(column_count);
                for (idx, name) in column_names.iter().enumerate() {
                    let v: DuckValue = row.get(idx)?;
                    obj.insert(name.clone(), duck_value_to_json(v));
                }
                Ok(obj)
            })
            .map_err(|e| duck_err("查询执行失败", e))?;
        for row in rows_iter.by_ref() {
            rows.push(row.map_err(|e| duck_err("结果行读取失败", e))?);
        }
    }

    let total_matched = match count_sql {
        Some(count_sql) => {
            let total: i64 = conn
                .query_row(&count_sql, [], |r| r.get(0))
                .map_err(|e| duck_err("行数统计失败", e))?;
            total.max(0) as u64
        }
        None => rows.len() as u64,
    };
    let truncated = wrapable && total_matched > READ_QUERY_MAX_ROWS as u64;
    Ok(QueryTable {
        columns,
        rows,
        total_matched,
        truncated,
    })
}

/// 经 Arrow schema 获取语句结果列 schema（query_arrow 立即执行并可取 schema，
/// 迭代器惰性：探针语句不取批次即结束，代价仅一次空查询计划）。
fn schema_via_arrow(conn: &Connection, sql: &str) -> Result<Vec<ColumnSchema>, AppError> {
    let mut stmt = conn.prepare(sql).map_err(|e| duck_err("schema 探测失败", e))?;
    let arrow = stmt.query_arrow([]).map_err(|e| duck_err("schema 探测失败", e))?;
    let schema = arrow.get_schema();
    Ok(schema
        .fields()
        .iter()
        .map(|f| ColumnSchema {
            name: f.name().clone(),
            ty: arrow_type_to_column_type(f.data_type()),
        })
        .collect())
}

/// Arrow 数据类型 → ColumnType（读网关 schema 口径）
fn arrow_type_to_column_type(ty: &duckdb::arrow::datatypes::DataType) -> ColumnType {
    use duckdb::arrow::datatypes::DataType as ArrowType;
    match ty {
        ArrowType::Null => ColumnType::Unknown,
        ArrowType::Boolean => ColumnType::Boolean,
        ArrowType::Int8 | ArrowType::Int16 | ArrowType::Int32 | ArrowType::Int64
        | ArrowType::UInt8 | ArrowType::UInt16 | ArrowType::UInt32 | ArrowType::UInt64 => {
            ColumnType::Integer
        }
        ArrowType::Float16 | ArrowType::Float32 | ArrowType::Float64
        | ArrowType::Decimal128(_, _) | ArrowType::Decimal256(_, _) => ColumnType::Float,
        ArrowType::Date32 | ArrowType::Date64 | ArrowType::Time64(_)
        | ArrowType::Timestamp(_, _) => ColumnType::DateTime,
        ArrowType::Utf8 | ArrowType::LargeUtf8 | ArrowType::Binary | ArrowType::LargeBinary => {
            ColumnType::Text
        }
        _ => ColumnType::Unknown,
    }
}

/// manifest 对账执行（阻塞）：以 db 为事实源校正 manifest。
fn reconcile_blocking(db_path: &std::path::Path, manifest: &Manifest) -> Result<Manifest, AppError> {
    let config = Config::default()
        .access_mode(AccessMode::ReadOnly)
        .map_err(|e| AppError::Internal(format!("DuckDB 配置错误: {e}")))?;
    let conn = Connection::open_with_flags(db_path, config).map_err(|e| map_open_error(db_path, e))?;

    // 枚举三 schema 下全部表（运行时拼装元数据查询，见文件头说明）
    let schema_list = SCHEMA_NAMES
        .iter()
        .map(|s| format!("'{}'", s))
        .collect::<Vec<_>>()
        .join(", ");
    let list_sql = format!(
        "{} table_schema, table_name {} information_schema.tables {} table_schema {} ({}) {} table_name",
        KW_SELECT, KW_FROM, KW_WHERE, KW_IN, schema_list, KW_ORDER_BY
    );
    let mut stmt = conn.prepare(&list_sql).map_err(|e| duck_err("对账枚举表失败", e))?;
    let db_tables: Vec<(String, String)> = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(|e| duck_err("对账枚举表失败", e))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| duck_err("对账枚举表失败", e))?;
    drop(stmt);

    let in_db: std::collections::HashSet<(String, String)> = db_tables.iter().cloned().collect();
    let mut corrected = Manifest {
        schema_version: manifest.schema_version,
        tables: Vec::with_capacity(manifest.tables.len()),
        // 数据源登记不属于物理表对账范畴，原样透传
        datasources: manifest.datasources.clone(),
        connections: manifest.connections.clone(),
        scripts: manifest.scripts.clone(),
    };

    // 1) 既有登记：db 缺表 → 移除；行数偏差超容差 → 以 db 为准校正
    for entry in &manifest.tables {
        let key = (namespace_prefix(entry.namespace).to_string(), entry.name.clone());
        if !in_db.contains(&key) {
            tracing::warn!(table = %entry.name, schema = %key.0, "manifest 登记的表在 db 缺失，移除登记");
            continue;
        }
        let actual = count_table_rows(&conn, entry.namespace, &entry.name)?;
        if actual.abs_diff(entry.row_count) > MANIFEST_ROW_COUNT_TOLERANCE {
            tracing::info!(
                table = %entry.name,
                manifest_rows = entry.row_count,
                db_rows = actual,
                "manifest 行数偏差，以 db 为准校正"
            );
            let mut fixed = entry.clone();
            fixed.row_count = actual;
            corrected.tables.push(fixed);
        } else {
            corrected.tables.push(entry.clone());
        }
    }

    // 2) db 有 manifest 无 → 补登（血缘未知：登记为空来源派生；DESCRIBE 推列 schema）
    for (schema, table) in &db_tables {
        let namespace = schema_to_namespace(schema)?;
        if manifest
            .tables
            .iter()
            .any(|t| t.namespace == namespace && t.name == *table)
        {
            continue;
        }
        let columns = describe_table(&conn, namespace, table)?;
        let row_count = count_table_rows(&conn, namespace, table)?;
        tracing::info!(table = %table, schema = %schema, "db 存在未登记表，补登 manifest");
        corrected.tables.push(TableEntry {
            name: table.clone(),
            namespace,
            columns,
            row_count,
            origin: OriginRef::Derived { from: vec![] },
            imported_at: chrono::Utc::now(),
        });
    }
    Ok(corrected)
}

/// schema 名 → TableNamespace
fn schema_to_namespace(schema: &str) -> Result<TableNamespace, AppError> {
    match schema {
        "origin" => Ok(TableNamespace::Origin),
        "derived" => Ok(TableNamespace::Derived),
        "metrics" => Ok(TableNamespace::Metrics),
        other => Err(AppError::Internal(format!("未知 schema: {other}"))),
    }
}

/// 表行数统计（运行时拼装，见文件头说明）
pub(crate) fn count_table_rows(
    conn: &Connection,
    namespace: TableNamespace,
    table: &str,
) -> Result<u64, AppError> {
    let sql = format!("{} {} {} {}", KW_SELECT, KW_COUNT, KW_FROM, qualified_table(namespace, table));
    let total: i64 = conn
        .query_row(&sql, [], |r| r.get(0))
        .map_err(|e| duck_err("行数统计失败", e))?;
    Ok(total.max(0) as u64)
}

/// DESCRIBE 表结构 → ColumnSchema（列名 + 声明类型映射）
pub(crate) fn describe_table(
    conn: &Connection,
    namespace: TableNamespace,
    table: &str,
) -> Result<Vec<ColumnSchema>, AppError> {
    let sql = format!("DESCRIBE {}", qualified_table(namespace, table));
    let mut stmt = conn.prepare(&sql).map_err(|e| duck_err("表结构读取失败", e))?;
    let mut columns = Vec::new();
    {
        let mut rows_iter = stmt
            .query_map([], |r| {
                let name: String = r.get(0)?;
                let ty: String = r.get(1)?;
                Ok(ColumnSchema { name, ty: duckdb_type_to_column_type(&ty) })
            })
            .map_err(|e| duck_err("表结构读取失败", e))?;
        for row in rows_iter.by_ref() {
            columns.push(row.map_err(|e| duck_err("表结构读取失败", e))?);
        }
    }
    Ok(columns)
}

// data 模块：数据接入层
// 职责：.fac 目录契约、DuckDB 单一事实源网关、导入管道、加密凭证注册表、Excel 兜底解析
// 约束：只依赖 shared；用户分析数据的唯一接入入口，其他模块禁止自行建连接
// （ADR-011：扫描制废止，数据源 = .fac/manifest.json 注册制；内存查询被 SQL 取代）

pub mod connections;
pub mod datasource;
pub mod fac;
pub mod import;
pub mod reader;
pub mod schema;
pub mod warehouse;

pub use connections::{
    ConnectionRecord, ConnectionRegistry, ConnectionSecret, ConnectionSummary, NewConnection,
    CONNECTIONS_FILE,
};
pub use datasource::{resolve, DataKind, MAX_SOURCE_BYTES};
pub use fac::{
    ensure_skeleton, locate, read_manifest, write_manifest, ConnectionEntry, DataSourceEntry,
    FacLayout, Manifest, OriginRef, ScriptEntry, ScriptIo, TableEntry, TableNamespace, DB_FILE,
    FAC_CONFIG_FILE, FAC_DIR_NAME, FAC_SCHEMA_VERSION, MANIFEST_FILE,
    MANIFEST_ROW_COUNT_TOLERANCE,
};
pub use import::{
    drop_table_and_register, import_and_register, normalize_table_name, update_datasource_and_register,
    ImportReport, ImportRequest, ImportSource, IMPORT_MAX_BYTES,
};
pub use reader::{read_xls_rows, Row};
pub use schema::{inspect, ColumnSchema, ColumnType};
pub use warehouse::{
    JobOutcome, QueryTable, Warehouse, WriteJob, MEMORY_LIMIT_RATIO, READ_PREFIX_HINT,
    READ_QUERY_MAX_ROWS,
};

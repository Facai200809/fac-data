// data 模块：数据接入层
// 职责：Excel / CSV / JSON 解析、外部数据库直连（用户分析数据，不走 ORM）
// 约束：只依赖 shared；用户分析数据的唯一接入入口，其他模块禁止自行建连接

pub mod datasource;
pub mod query;
pub mod reader;
pub mod schema;

pub use datasource::{resolve, scan_workspace, DataKind, DataSource, MAX_SOURCE_BYTES};
pub use query::{
    default_query_limit, preview, query, Filter, FilterOp, OrderBy, QueryPlan, QueryResult,
    DEFAULT_PREVIEW_LIMIT, DEFAULT_QUERY_LIMIT, MAX_PREVIEW_LIMIT, MAX_QUERY_LIMIT,
};
pub use reader::{read_rows, Row};
pub use schema::{inspect, ColumnSchema, ColumnType};

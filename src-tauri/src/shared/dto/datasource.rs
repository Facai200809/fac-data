// shared/dto/datasource.rs：数据源 IPC DTO（ADR-011 步骤 08）。
// 约束：shared 是叶子模块——不引用 data 类型，实体镜像结构在此定义，
//       app 层做 data 类型 → DTO 转换；字段名与前端 types/data.ts 镜像一致。
// 脱敏红线：连接 DTO 只含非敏感参数 + 凭证状态（ok/broken），明文/密文不出 data 模块。

use serde::{Deserialize, Serialize};

/// 列 schema DTO（列名 + 推断类型小写镜像：integer/float/boolean/datetime/text/unknown）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnSchemaDto {
    pub name: String,
    pub ty: String,
}

/// 表登记项 DTO（manifest TableEntry 的 IPC 镜像）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TableDto {
    pub name: String,
    /// origin | derived | metrics
    pub namespace: String,
    pub columns: Vec<ColumnSchemaDto>,
    pub row_count: u64,
    /// 血缘引用（OriginRef 原样序列化：file/connection/derived）
    pub origin: serde_json::Value,
    /// RFC3339 时间戳
    pub imported_at: String,
}

/// fac_open 状态 DTO（表数/连接数）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FacStatusDto {
    pub tables: usize,
    pub connections: usize,
}

/// 数据源登记条目 DTO（manifest DataSourceEntry 的 IPC 镜像；
/// rowCount 由 app 层 join manifest.tables 现算，表已失效回 None）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataSourceDto {
    pub id: String,
    /// 数据源名称
    pub name: String,
    /// 显示别名（可空；展示侧 alias ?? name）
    pub alias: Option<String>,
    /// 源路径（workspace 相对路径）
    pub source: String,
    /// origin | derived | metrics
    pub namespace: String,
    /// DuckDB 对应表名
    pub table: String,
    pub row_count: Option<u64>,
    /// RFC3339 时间戳（最近更新时间）
    pub updated_at: String,
}

/// 导入报告 DTO（血缘 origin 仅内部登记用，不出 IPC 面；datasourceId 为登记条目 id）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReportDto {
    pub table: String,
    /// origin | derived | metrics
    pub namespace: String,
    pub row_count: u64,
    pub columns: Vec<ColumnSchemaDto>,
    pub datasource_id: String,
}

/// 查询结果 DTO（读网关 QueryTable 的 IPC 镜像）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryTableDto {
    pub columns: Vec<ColumnSchemaDto>,
    /// 行集合（JSON 对象数组，键 = 列名）
    pub rows: Vec<serde_json::Value>,
    /// LIMIT 前总数
    pub total_matched: u64,
    /// 是否被 LIMIT 截断
    pub truncated: bool,
}

/// 连接 DTO（脱敏：仅非敏感参数 + 凭证状态）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionDto {
    pub id: String,
    /// postgres | mysql | sqlite
    pub kind: String,
    pub host: String,
    pub port: u16,
    pub database: String,
    pub user: String,
    /// ok（密文可解密）/ broken（盐不匹配或密文损坏，需重新录入）
    pub secret_state: String,
}

/// 新建连接入参 DTO（secret 明文仅经内存，不落日志与 manifest）
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewConnectionDto {
    /// postgres | mysql | sqlite
    pub kind: String,
    pub host: String,
    pub port: u16,
    pub database: String,
    pub user: String,
    /// 密码/凭证；sqlite 类无凭证可缺省
    #[serde(default)]
    pub secret: Option<String>,
}

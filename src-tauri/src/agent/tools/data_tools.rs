// agent/tools/data_tools.rs：数据接入组 4 工具（ADR-011 注册制工具面）。
// list_datasources / inspect_schema / sql_query / import_data——
// 全部为 data 公开 API 薄包装：schema 声明 + 入参校验 + 结果 JSON 化。
// 数据源 = .fac/manifest.json 注册表 + DuckDB 单一事实源（扫描制与内存查询已废止）。
// warehouse 句柄经 agent::data_gw 注入（app 层 fac_open 注册），入参反序列化失败统一归
// InvalidArgs 并附原始错误——循环层会把错误文本回传模型自纠。
// limit 常量引用 data 模块同一常量，杜绝双写漂移。

use std::sync::OnceLock;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::agent::data_gw;
use crate::agent::tools::static_desc;
use crate::data;
use crate::shared::error::AppError;
use crate::shared::tool::{Tool, ToolContext, ToolDesc, ToolOutput};

/// 序列化失败兜底（内部错误，正常不应发生）
fn to_json_string<T: serde::Serialize>(value: &T) -> Result<String, AppError> {
    serde_json::to_string(value).map_err(|e| AppError::Internal(format!("序列化失败: {e}")))
}

/// 取当前 workspace 的 warehouse 句柄（未注册 = 项目数据页尚未打开过）
fn warehouse_of(ctx: &ToolContext) -> Result<std::sync::Arc<data::Warehouse>, AppError> {
    data_gw::warehouse_for(&ctx.workspace).ok_or_else(|| {
        AppError::Internal("项目 .fac 数据库未就绪（warehouse 未注册），请先打开项目数据页".into())
    })
}

/// 取当前项目 manifest（.fac 未初始化 → 空白 manifest，容错无数据项目）
fn manifest_of(ctx: &ToolContext) -> Result<data::Manifest, AppError> {
    let layout = match data::locate(&ctx.workspace) {
        Ok(l) => l,
        Err(AppError::NotFound(_)) => return Ok(data::Manifest::default()),
        Err(e) => return Err(e),
    };
    data::read_manifest(&layout)
}

// ─────────────────────────── list_datasources ───────────────────────────

/// 列出当前项目 .fac manifest 已注册的数据源（表 + 连接 + 脚本）
pub struct ListDatasourcesTool;

static LIST_DATASOURCES_DESC: OnceLock<ToolDesc> = OnceLock::new();

#[async_trait]
impl Tool for ListDatasourcesTool {
    fn desc(&self) -> &ToolDesc {
        static_desc(
            &LIST_DATASOURCES_DESC,
            "list_datasources",
            "列出当前项目已注册的数据源。返回 JSON：tables（表登记项数组，每项含 name、namespace（origin/derived/metrics）、columns（列 schema）、rowCount、origin（血缘）、importedAt）、connections（外部连接登记数组，脱敏）、scripts（脚本登记数组）。.fac 未初始化或尚未导入任何表时返回空数组。",
            json!({"type": "object", "properties": {}, "additionalProperties": false}),
        )
    }

    async fn execute(&self, ctx: &ToolContext, _args: Value) -> Result<ToolOutput, AppError> {
        let manifest = manifest_of(ctx)?;
        Ok(ToolOutput::text_only(to_json_string(&manifest)?))
    }
}

// ─────────────────────────── inspect_schema ───────────────────────────

/// inspect_schema 入参
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InspectSchemaArgs {
    table: String,
    /// 表命名空间，缺省 origin
    #[serde(default)]
    namespace: Option<data::TableNamespace>,
}

/// 查看已注册表的结构（列名 + 类型，manifest 缓存优先）
pub struct InspectSchemaTool;

static INSPECT_SCHEMA_DESC: OnceLock<ToolDesc> = OnceLock::new();

#[async_trait]
impl Tool for InspectSchemaTool {
    fn desc(&self) -> &ToolDesc {
        static_desc(
            &INSPECT_SCHEMA_DESC,
            "inspect_schema",
            "查看指定已注册表的列结构：列数组 JSON，每项含 name（列名）与 ty（推断类型 integer/float/boolean/datetime/text/unknown）。表必须先经 import_data 导入（或 manifest 已登记）；未登记时报错提示先导入。",
            json!({
                "type": "object",
                "properties": {
                    "table": {"type": "string", "description": "表名（list_datasources 返回的 name）"},
                    "namespace": {"type": "string", "enum": ["origin", "derived", "metrics"], "description": "表命名空间，缺省 origin"}
                },
                "required": ["table"],
                "additionalProperties": false
            }),
        )
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> Result<ToolOutput, AppError> {
        let a: InspectSchemaArgs = serde_json::from_value(args)
            .map_err(|e| AppError::InvalidArgs(format!("inspect_schema 入参错误: {e}")))?;
        let namespace = a.namespace.unwrap_or(data::TableNamespace::Origin);
        let manifest = manifest_of(ctx)?;
        let entry = manifest
            .tables
            .iter()
            .find(|t| t.namespace == namespace && t.name == a.table)
            .ok_or_else(|| {
                AppError::InvalidArgs(format!(
                    "表未登记: {}（namespace {namespace:?}），先调用 import_data 导入",
                    a.table
                ))
            })?;
        Ok(ToolOutput::text_only(to_json_string(&entry.columns)?))
    }
}

// ─────────────────────────── sql_query ───────────────────────────

/// sql_query 入参
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SqlQueryArgs {
    /// SELECT / WITH 语句（DESCRIBE/SHOW/PRAGMA 元数据语句亦可）
    sql: String,
}

/// 对 DuckDB 单一事实源执行只读 SQL 查询（preview/query 合并升级）
pub struct SqlQueryTool;

static SQL_QUERY_DESC: OnceLock<ToolDesc> = OnceLock::new();

#[async_trait]
impl Tool for SqlQueryTool {
    fn desc(&self) -> &ToolDesc {
        static_desc(
            &SQL_QUERY_DESC,
            "sql_query",
            &format!(
                "对项目 DuckDB 数据库执行只读 SQL 查询，返回 QueryTable JSON（columns/rows/totalMatched/truncated）。连接为 READ_ONLY：origin 等所有表物理不可写，仅接受 {} 开头的语句；超过 {} 行自动截断（truncated 标记），totalMatched 为截断前总行数。列名以 inspect_schema 结果为准；跨 schema 表用 origin.表名 / derived.表名 / metrics.表名 限定。",
                data::READ_PREFIX_HINT,
                data::READ_QUERY_MAX_ROWS
            ),
            json!({
                "type": "object",
                "properties": {
                    "sql": {"type": "string", "description": "SELECT/WITH 语句（DuckDB 方言）"}
                },
                "required": ["sql"],
                "additionalProperties": false
            }),
        )
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> Result<ToolOutput, AppError> {
        let a: SqlQueryArgs = serde_json::from_value(args)
            .map_err(|e| AppError::InvalidArgs(format!("sql_query 入参错误: {e}")))?;
        let warehouse = warehouse_of(ctx)?;
        let result = warehouse.read_query(&a.sql).await?;
        Ok(ToolOutput::text_only(to_json_string(&result)?))
    }
}

// ─────────────────────────── import_data ───────────────────────────

/// import_data 入参
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportDataArgs {
    /// workspace 内相对路径（防穿越校验后导入）
    path: String,
    /// xlsx/xls 工作表名，缺省取第一个可见 sheet
    #[serde(default)]
    sheet: Option<String>,
}

/// agent 自助接数：导入 workspace 内文件到 origin 并登记 manifest
pub struct ImportDataTool;

static IMPORT_DATA_DESC: OnceLock<ToolDesc> = OnceLock::new();

#[async_trait]
impl Tool for ImportDataTool {
    fn desc(&self) -> &ToolDesc {
        static_desc(
            &IMPORT_DATA_DESC,
            "import_data",
            &format!(
                "把 workspace 内的数据文件新建为 origin 数据源并登记（支持 csv/json/xlsx/xls）。path 必须是 workspace 内相对路径（不能引用 workspace 外或穿越路径）。新建语义：归一化表名已存在时报错（更新已有数据源请走应用侧更新入口）。返回导入报告 JSON（table/namespace/rowCount/columns/datasourceId）。文件大小上限 {} MiB。",
                data::IMPORT_MAX_BYTES / (1024 * 1024)
            ),
            json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "workspace 内数据文件相对路径"},
                    "sheet": {"type": "string", "description": "xlsx/xls 工作表名，缺省取第一个可见 sheet"}
                },
                "required": ["path"],
                "additionalProperties": false
            }),
        )
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> Result<ToolOutput, AppError> {
        let a: ImportDataArgs = serde_json::from_value(args)
            .map_err(|e| AppError::InvalidArgs(format!("import_data 入参错误: {e}")))?;
        // 安全边界：仅 workspace 内文件（resolve 做防目录穿越与符号链接逃逸校验）
        let abs = data::resolve(&ctx.workspace, &a.path)?;
        let layout = data::locate(&ctx.workspace)?;
        let warehouse = warehouse_of(ctx)?;
        let report = data::import_and_register(
            &warehouse,
            &layout,
            data::ImportRequest {
                source: data::ImportSource::FilePath {
                    path: abs,
                    sheet: a.sheet,
                },
                // agent 新建导入不指定数据源命名（name 缺省取文件 stem，alias 空）
                name: None,
                alias: None,
            },
        )
        .await?;
        Ok(ToolOutput::text_only(to_json_string(&report)?))
    }
}

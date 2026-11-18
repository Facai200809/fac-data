// agent/tools/data_tools.rs：数据接入组 4 工具。
// list_datasources / inspect_schema / preview_data / query_data——
// 全部为 data 公开 API 的薄包装：schema 声明 + 入参校验 + 结果 JSON 化。
// 入参反序列化失败统一归 InvalidArgs 并附原始错误——循环层会把错误文本回传模型自纠
// （计划 05 要点 2）。limit 常量引用 data 模块同一常量，杜绝双写漂移（计划 05 要点 4）。

use std::sync::OnceLock;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::agent::tools::static_desc;
use crate::data;
use crate::shared::error::AppError;
use crate::shared::tool::{Tool, ToolContext, ToolDesc, ToolOutput};

/// 序列化失败兜底（内部错误，正常不应发生）
fn to_json_string<T: serde::Serialize>(value: &T) -> Result<String, AppError> {
    serde_json::to_string(value).map_err(|e| AppError::Internal(format!("序列化失败: {e}")))
}

// ─────────────────────────── list_datasources ───────────────────────────

/// 列出 workspace 下全部数据源文件（只 stat 元数据，不读文件内容）
pub struct ListDatasourcesTool;

static LIST_DATASOURCES_DESC: OnceLock<ToolDesc> = OnceLock::new();

#[async_trait]
impl Tool for ListDatasourcesTool {
    fn desc(&self) -> &ToolDesc {
        static_desc(
            &LIST_DATASOURCES_DESC,
            "list_datasources",
            "列出当前项目 workspace 下全部数据源文件（Excel/CSV/JSON）。返回数据源数组 JSON，每项含 id（workspace 相对路径，后续工具入参用它）、name、kind、sizeBytes。不读取文件内容。",
            json!({"type": "object", "properties": {}, "additionalProperties": false}),
        )
    }

    async fn execute(&self, ctx: &ToolContext, _args: Value) -> Result<ToolOutput, AppError> {
        let sources = data::scan_workspace(&ctx.workspace)?;
        Ok(ToolOutput::text_only(to_json_string(&sources)?))
    }
}

// ─────────────────────────── inspect_schema ───────────────────────────

/// inspect_schema 入参
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InspectSchemaArgs {
    source_id: String,
}

/// 查看数据源表结构（列名 + 推断类型）
pub struct InspectSchemaTool;

static INSPECT_SCHEMA_DESC: OnceLock<ToolDesc> = OnceLock::new();

#[async_trait]
impl Tool for InspectSchemaTool {
    fn desc(&self) -> &ToolDesc {
        static_desc(
            &INSPECT_SCHEMA_DESC,
            "inspect_schema",
            "查看指定数据源的表结构：列名数组 JSON，每项含 name（列名）与 ty（推断类型 integer/float/boolean/datetime/text/unknown）。数据源类型由取样推断，仅供参考。",
            json!({
                "type": "object",
                "properties": {
                    "sourceId": {"type": "string", "description": "数据源 id（list_datasources 返回的 id，workspace 相对路径）"}
                },
                "required": ["sourceId"],
                "additionalProperties": false
            }),
        )
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> Result<ToolOutput, AppError> {
        let a: InspectSchemaArgs = serde_json::from_value(args)
            .map_err(|e| AppError::InvalidArgs(format!("inspect_schema 入参错误: {e}")))?;
        let rows = data::read_rows(&ctx.workspace, &a.source_id)?;
        let columns = data::inspect(&rows);
        Ok(ToolOutput::text_only(to_json_string(&columns)?))
    }
}

// ─────────────────────────── preview_data ───────────────────────────

/// preview_data 入参
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PreviewDataArgs {
    source_id: String,
    #[serde(default = "default_preview_limit")]
    limit: usize,
}

/// preview 默认行数（与 data 模块常量同源）
fn default_preview_limit() -> usize {
    data::DEFAULT_PREVIEW_LIMIT
}

/// 采样预览数据源前 N 行
pub struct PreviewDataTool;

static PREVIEW_DATA_DESC: OnceLock<ToolDesc> = OnceLock::new();

#[async_trait]
impl Tool for PreviewDataTool {
    fn desc(&self) -> &ToolDesc {
        static_desc(
            &PREVIEW_DATA_DESC,
            "preview_data",
            &format!(
                "采样预览指定数据源的前 N 行（默认 {}，上限 {}）。返回 QueryResult JSON：columns（结果集列名）、rows（行对象数组）、totalMatched（本次可见总行数）、truncated（是否被截断）。",
                data::DEFAULT_PREVIEW_LIMIT,
                data::MAX_PREVIEW_LIMIT
            ),
            json!({
                "type": "object",
                "properties": {
                    "sourceId": {"type": "string", "description": "数据源 id"},
                    "limit": {"type": "integer", "minimum": 1, "maximum": data::MAX_PREVIEW_LIMIT, "description": "返回行数"}
                },
                "required": ["sourceId"],
                "additionalProperties": false
            }),
        )
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> Result<ToolOutput, AppError> {
        let a: PreviewDataArgs = serde_json::from_value(args)
            .map_err(|e| AppError::InvalidArgs(format!("preview_data 入参错误: {e}")))?;
        let rows = data::read_rows(&ctx.workspace, &a.source_id)?;
        let result = data::preview(&rows, a.limit)?;
        Ok(ToolOutput::text_only(to_json_string(&result)?))
    }
}

// ─────────────────────────── query_data ───────────────────────────

/// query_data 入参（QueryPlan 形态 + 数据源 id）
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct QueryDataArgs {
    source_id: String,
    #[serde(default)]
    filters: Vec<data::Filter>,
    order_by: Option<data::OrderBy>,
    #[serde(default = "data::default_query_limit")]
    limit: usize,
    #[serde(default)]
    offset: usize,
}

/// 结构化查询数据源（过滤 / 排序 / 分页）
pub struct QueryDataTool;

static QUERY_DATA_DESC: OnceLock<ToolDesc> = OnceLock::new();

#[async_trait]
impl Tool for QueryDataTool {
    fn desc(&self) -> &ToolDesc {
        static_desc(
            &QUERY_DATA_DESC,
            "query_data",
            &format!(
                "对指定数据源执行结构化查询（过滤 → 排序 → offset/limit），纯内存条件查询、不生成 SQL。返回 QueryResult JSON（columns/rows/totalMatched/truncated），totalMatched 为过滤后总行数，可据此判断是否翻页。类型不匹配的行在过滤时静默出局；引用不存在的列名会报错。limit 默认 {}，上限 {}。",
                data::DEFAULT_QUERY_LIMIT,
                data::MAX_QUERY_LIMIT
            ),
            json!({
                "type": "object",
                "properties": {
                    "sourceId": {"type": "string", "description": "数据源 id"},
                    "filters": {
                        "type": "array",
                        "description": "过滤条件数组，全部条件为 AND 关系",
                        "items": {
                            "type": "object",
                            "properties": {
                                "column": {"type": "string", "description": "列名"},
                                "op": {"type": "string", "enum": ["eq", "ne", "gt", "ge", "lt", "le", "contains"], "description": "比较操作符；contains 为子串匹配（大小写敏感）"},
                                "value": {"description": "比较目标值（number/string/boolean）"}
                            },
                            "required": ["column", "op", "value"],
                            "additionalProperties": false
                        }
                    },
                    "orderBy": {
                        "type": "object",
                        "properties": {
                            "column": {"type": "string", "description": "排序列名"},
                            "desc": {"type": "boolean", "description": "是否降序"}
                        },
                        "required": ["column", "desc"],
                        "additionalProperties": false
                    },
                    "limit": {"type": "integer", "minimum": 1, "maximum": data::MAX_QUERY_LIMIT, "description": "返回行数"},
                    "offset": {"type": "integer", "minimum": 0, "description": "跳过行数"}
                },
                "required": ["sourceId"],
                "additionalProperties": false
            }),
        )
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> Result<ToolOutput, AppError> {
        let a: QueryDataArgs = serde_json::from_value(args)
            .map_err(|e| AppError::InvalidArgs(format!("query_data 入参错误: {e}")))?;
        let plan = data::QueryPlan {
            filters: a.filters,
            order_by: a.order_by,
            limit: a.limit,
            offset: a.offset,
        };
        let rows = data::read_rows(&ctx.workspace, &a.source_id)?;
        let result = data::query(&rows, &plan)?;
        Ok(ToolOutput::text_only(to_json_string(&result)?))
    }
}

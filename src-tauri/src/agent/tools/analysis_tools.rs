// agent/tools/analysis_tools.rs：分析组 2 工具。
// describe_stats / gen_chart_config——data×analysis 的合法汇合点：同层禁互依，
// 唯一合法的协作调度方是 agent（架构分层约定）。读数与统计在工具层一次调用内完成，
// 模型无感（计划 06 要点 1）。类型镜像（ColumnSchema → ColumnDesc）在本层完成。
// ADR-011：入参从扫描制 sourceId 改为注册制表名；行经 warehouse 只读网关拉取
// （自动 LIMIT 注入封顶，超大表描述统计取前 N 行样本，口径在描述中说明）。

use std::sync::OnceLock;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::agent::tools::static_desc;
use crate::analysis;
use crate::data;
use crate::shared::error::AppError;
use crate::shared::tool::{Tool, ToolContext, ToolDesc, ToolOutput};

/// 序列化失败兜底（内部错误，正常不应发生）
fn to_json_string<T: serde::Serialize>(value: &T) -> Result<String, AppError> {
    serde_json::to_string(value).map_err(|e| AppError::Internal(format!("序列化失败: {e}")))
}

/// 取当前 workspace 的 warehouse 句柄（未注册 = 项目数据页尚未打开过）
fn warehouse_of(ctx: &ToolContext) -> Result<std::sync::Arc<data::Warehouse>, AppError> {
    crate::agent::data_gw::warehouse_for(&ctx.workspace).ok_or_else(|| {
        AppError::Internal("项目 .fac 数据库未就绪（warehouse 未注册），请先打开项目数据页".into())
    })
}

/// 表入参公共校验：表名 + 命名空间（缺省 origin）
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TableArgs {
    table: String,
    #[serde(default)]
    namespace: Option<data::TableNamespace>,
}

impl TableArgs {
    fn namespace(&self) -> data::TableNamespace {
        self.namespace.unwrap_or(data::TableNamespace::Origin)
    }
}

/// 经只读网关拉取整表行集合（SELECT * 全量，受 READ_QUERY_MAX_ROWS 封顶）。
/// 表先经 manifest 注册校验（防未登记表与注入面），标识符统一引用转义。
async fn fetch_table_rows(
    ctx: &ToolContext,
    namespace: data::TableNamespace,
    table: &str,
) -> Result<(Vec<data::Row>, Vec<data::ColumnSchema>), AppError> {
    let warehouse = warehouse_of(ctx)?;
    let manifest = read_manifest_for(ctx)?;
    manifest
        .tables
        .iter()
        .find(|t| t.namespace == namespace && t.name == table)
        .ok_or_else(|| {
            AppError::InvalidArgs(format!(
                "表未登记: {table}（namespace {}），先调用 import_data 导入",
                namespace_prefix_of(namespace)
            ))
        })?;
    // 表名已过注册表校验（登记表名均经 normalize 归一化），仍统一引用转义防御
    let sql = format!(
        "{} * {} {}.\"{}\"",
        "SELECT",
        "FROM",
        namespace_prefix_of(namespace),
        table.replace('"', "\"\"")
    );
    let result = warehouse.read_query(&sql).await?;
    Ok((result.rows, result.columns))
}

/// manifest 读取（.fac 未初始化 → 空白 manifest，容错无数据项目）
fn read_manifest_for(ctx: &ToolContext) -> Result<data::Manifest, AppError> {
    let layout = match data::locate(&ctx.workspace) {
        Ok(l) => l,
        Err(AppError::NotFound(_)) => return Ok(data::Manifest::default()),
        Err(e) => return Err(e),
    };
    data::read_manifest(&layout)
}

/// TableNamespace → schema 名（展示文案用）
fn namespace_prefix_of(namespace: data::TableNamespace) -> &'static str {
    match namespace {
        data::TableNamespace::Origin => "origin",
        data::TableNamespace::Derived => "derived",
        data::TableNamespace::Metrics => "metrics",
    }
}

/// data::ColumnType → analysis 侧小写字符串镜像（analysis 不依赖 data 的解法，计划 04 要点 1）
fn column_type_name(ty: data::ColumnType) -> &'static str {
    match ty {
        data::ColumnType::Text => "text",
        data::ColumnType::Integer => "integer",
        data::ColumnType::Float => "float",
        data::ColumnType::Boolean => "boolean",
        data::ColumnType::DateTime => "datetime",
        data::ColumnType::Unknown => "unknown",
    }
}

// ─────────────────────────── describe_stats ───────────────────────────

/// describe_stats 入参
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DescribeStatsArgs {
    #[serde(flatten)]
    target: TableArgs,
    /// 指定列名子集；缺省 = 全部列
    #[serde(default)]
    columns: Vec<String>,
}

/// 列级描述统计（数值列六数概括；分类列 unique + top10）
pub struct DescribeStatsTool;

static DESCRIBE_STATS_DESC: OnceLock<ToolDesc> = OnceLock::new();

#[async_trait]
impl Tool for DescribeStatsTool {
    fn desc(&self) -> &ToolDesc {
        static_desc(
            &DESCRIBE_STATS_DESC,
            "describe_stats",
            &format!(
                "对指定已注册表做列级描述统计。数值列（integer/float）返回均值、样本标准差、min/max/Q1/median/Q3；其余列（含 boolean/datetime）返回 unique 数与频次 top10。返回 ColumnStats 数组 JSON（column/kind/count/missing/numeric/categorical）。超大表取前 {} 行样本统计（totalMatched 反映全表行数）。",
                data::READ_QUERY_MAX_ROWS
            ),
            json!({
                "type": "object",
                "properties": {
                    "table": {"type": "string", "description": "表名（list_datasources 返回的 name）"},
                    "namespace": {"type": "string", "enum": ["origin", "derived", "metrics"], "description": "表命名空间，缺省 origin"},
                    "columns": {"type": "array", "items": {"type": "string"}, "description": "要统计的列名子集；缺省 = 全部列"}
                },
                "required": ["table"],
                "additionalProperties": false
            }),
        )
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> Result<ToolOutput, AppError> {
        let a: DescribeStatsArgs = serde_json::from_value(args)
            .map_err(|e| AppError::InvalidArgs(format!("describe_stats 入参错误: {e}")))?;
        let (rows, schemas) = fetch_table_rows(ctx, a.target.namespace(), &a.target.table).await?;
        // 指定列子集时校验列名存在（模型参数错误必须反馈，静默空结果会误导）
        if !a.columns.is_empty() {
            let known: Vec<&str> = schemas.iter().map(|s| s.name.as_str()).collect();
            for name in &a.columns {
                if !known.contains(&name.as_str()) {
                    return Err(AppError::InvalidArgs(format!("未知列名: {name}")));
                }
            }
        }
        let selected: Option<Vec<&str>> = if a.columns.is_empty() {
            None
        } else {
            Some(a.columns.iter().map(|c| c.as_str()).collect())
        };
        let descs: Vec<analysis::ColumnDesc> = schemas
            .iter()
            .filter(|s| {
                selected
                    .as_ref()
                    .map(|set| set.contains(&s.name.as_str()))
                    .unwrap_or(true)
            })
            .map(|s| analysis::ColumnDesc {
                name: s.name.clone(),
                ty: column_type_name(s.ty).to_string(),
            })
            .collect();
        let stats = analysis::describe(&descs, &rows)?;
        Ok(ToolOutput::text_only(to_json_string(&stats)?))
    }
}

// ─────────────────────────── gen_chart_config ───────────────────────────

/// gen_chart_config 入参（ChartSpec 直接复用 analysis 的 Deserialize 结构，计划 06 要点 4）
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GenChartConfigArgs {
    #[serde(flatten)]
    target: TableArgs,
    spec: analysis::ChartSpec,
}

/// 图表配置生成（group by 维度列 + 度量聚合 → 已聚合数据 + encodings）
pub struct GenChartConfigTool;

static GEN_CHART_CONFIG_DESC: OnceLock<ToolDesc> = OnceLock::new();

#[async_trait]
impl Tool for GenChartConfigTool {
    fn desc(&self) -> &ToolDesc {
        static_desc(
            &GEN_CHART_CONFIG_DESC,
            "gen_chart_config",
            &format!(
                "为指定已注册表生成图表配置：按维度列分组、对度量列做聚合（sum/count/avg/min/max），输出含已聚合 data 数组与 encodings 的自定义 JSON 配置，前端拿到即可渲染。聚合字段名固定为「<列名>_<聚合>」（如 sales_sum）。结果组数上限默认 {}、最大 {}，按第一个度量降序取 top N（超出丢弃，不合并 other）。超大表聚合基于前 {} 行样本。",
                analysis::DEFAULT_CHART_LIMIT,
                analysis::MAX_CHART_LIMIT,
                data::READ_QUERY_MAX_ROWS
            ),
            json!({
                "type": "object",
                "properties": {
                    "table": {"type": "string", "description": "表名（list_datasources 返回的 name）"},
                    "namespace": {"type": "string", "enum": ["origin", "derived", "metrics"], "description": "表命名空间，缺省 origin"},
                    "spec": {
                        "type": "object",
                        "properties": {
                            "chartType": {"type": "string", "enum": ["bar", "line", "pie", "scatter"], "description": "图表类型"},
                            "title": {"type": "string", "description": "图表标题"},
                            "dimension": {"type": "string", "description": "维度列（group by 的键；x 轴/类别）"},
                            "measures": {
                                "type": "array",
                                "description": "度量组：对某列做某聚合（count 忽略列值仅计数）",
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "column": {"type": "string", "description": "度量列名"},
                                        "agg": {"type": "string", "enum": ["sum", "count", "avg", "min", "max"], "description": "聚合方式"}
                                    },
                                    "required": ["column", "agg"],
                                    "additionalProperties": false
                                }
                            },
                            "limit": {"type": "integer", "minimum": 1, "maximum": analysis::MAX_CHART_LIMIT, "description": "结果组数上限"}
                        },
                        "required": ["chartType", "dimension", "measures"],
                        "additionalProperties": false
                    }
                },
                "required": ["table", "spec"],
                "additionalProperties": false
            }),
        )
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> Result<ToolOutput, AppError> {
        let a: GenChartConfigArgs = serde_json::from_value(args)
            .map_err(|e| AppError::InvalidArgs(format!("gen_chart_config 入参错误: {e}")))?;
        let (rows, _schemas) = fetch_table_rows(ctx, a.target.namespace(), &a.target.table).await?;
        let config = analysis::gen_chart_config(&a.spec, &rows)?;
        Ok(ToolOutput::text_only(to_json_string(&config)?))
    }
}

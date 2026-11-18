// data/query.rs：纯内存结构化查询（过滤 / 排序 / 分页）与采样预览。
// 首包为结构化条件（Filter/OrderBy）而非 SQL：外部文件无 SQL 引擎，引入嵌入式 SQL
// 超出首包最小闭环，且天然规避硬编码 SQL 红线（计划 03 要点 1）。
// 语义要点：类型不匹配行静默出局（数据质量问题，继续探索）；未知列名报
// InvalidArgs（模型参数错误，必须反馈纠正）——两类错误方向相反（计划 03 要点 3）。

use std::cmp::Ordering;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::data::reader::Row;
use crate::shared::error::AppError;

/// preview 默认返回行数
pub const DEFAULT_PREVIEW_LIMIT: usize = 20;
/// preview 行数上限
pub const MAX_PREVIEW_LIMIT: usize = 100;
/// 查询默认返回行数
pub const DEFAULT_QUERY_LIMIT: usize = 50;
/// 查询行数上限
pub const MAX_QUERY_LIMIT: usize = 1000;

/// QueryPlan.limit 的 serde 默认值（工具 schema 文本引用同一常量，杜绝双写漂移）
pub fn default_query_limit() -> usize {
    DEFAULT_QUERY_LIMIT
}

/// 过滤操作符
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FilterOp {
    Eq,
    Ne,
    Gt,
    Ge,
    Lt,
    Le,
    Contains,
}

/// 单个过滤条件
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Filter {
    pub column: String,
    pub op: FilterOp,
    /// 比较目标值（number / string / boolean）
    pub value: Value,
}

/// 排序条件
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderBy {
    pub column: String,
    pub desc: bool,
}

/// 查询计划：结构化条件（非 SQL），由模型经工具入参给出
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryPlan {
    #[serde(default)]
    pub filters: Vec<Filter>,
    pub order_by: Option<OrderBy>,
    /// 返回行数上限（默认 50，最大 1000，超界 → `AppError::InvalidArgs`）
    #[serde(default = "default_query_limit")]
    pub limit: usize,
    #[serde(default)]
    pub offset: usize,
}

/// 查询结果：含 total_matched（分页前过滤后总行数）与 truncated（是否被截断），
/// 让模型不必反复全量拉取就能判断数据规模与是否翻页（计划 03 要点 4）。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryResult {
    /// 结果集列名（保持原表列序）
    pub columns: Vec<String>,
    pub rows: Vec<Row>,
    /// 过滤后总行数（分页前的 matched 数，供模型判断是否需要翻页）
    pub total_matched: u64,
    /// 实际返回行数是否被 offset/limit 截断
    pub truncated: bool,
}

/// 执行查询：filter → order → offset/limit。纯内存，无 IO。
pub fn query(rows: &[Row], plan: &QueryPlan) -> Result<QueryResult, AppError> {
    if plan.limit == 0 {
        return Err(AppError::InvalidArgs("limit 不能为 0".to_string()));
    }
    if plan.limit > MAX_QUERY_LIMIT {
        return Err(AppError::InvalidArgs(format!(
            "limit 超过上限 {MAX_QUERY_LIMIT}"
        )));
    }
    validate_columns(rows, &plan.filters.iter().map(|f| &f.column).collect::<Vec<_>>())?;
    if let Some(order) = &plan.order_by {
        validate_columns(rows, &[&order.column])?;
    }

    let matched: Vec<&Row> = rows
        .iter()
        .filter(|row| plan.filters.iter().all(|f| filter_matches(row, f)))
        .collect();

    let mut sorted: Vec<&Row> = matched.clone();
    if let Some(order) = &plan.order_by {
        sorted.sort_by(|a, b| {
            let ord = compare_for_order(a, b, &order.column);
            if order.desc {
                ord.reverse()
            } else {
                ord
            }
        });
    }

    let total_matched = sorted.len() as u64;
    let page: Vec<Row> = sorted
        .into_iter()
        .skip(plan.offset)
        .take(plan.limit)
        .cloned()
        .collect();
    let truncated = total_matched > (plan.offset + page.len()) as u64;
    Ok(QueryResult {
        columns: collect_columns(&page),
        rows: page,
        total_matched,
        truncated,
    })
}

/// 采样预览：前 limit 行（默认 20，最大 100）。
pub fn preview(rows: &[Row], limit: usize) -> Result<QueryResult, AppError> {
    if limit == 0 {
        return Err(AppError::InvalidArgs("limit 不能为 0".to_string()));
    }
    if limit > MAX_PREVIEW_LIMIT {
        return Err(AppError::InvalidArgs(format!(
            "preview limit 超过上限 {MAX_PREVIEW_LIMIT}"
        )));
    }
    let plan = QueryPlan {
        filters: Vec::new(),
        order_by: None,
        limit,
        offset: 0,
    };
    query(rows, &plan)
}

/// 校验引用列存在（union of row keys）：未知列 → InvalidArgs。
fn validate_columns(rows: &[Row], columns: &[&String]) -> Result<(), AppError> {
    let known: Vec<&str> = rows.iter().flat_map(|r| r.keys().map(|k| k.as_str())).collect();
    for column in columns {
        if !known.contains(&column.as_str()) {
            return Err(AppError::InvalidArgs(format!("未知列名: {column}")));
        }
    }
    Ok(())
}

/// 单行是否满足过滤条件：类型不匹配 → 不含（筛选语义，坏值行静默出局）。
fn filter_matches(row: &Row, filter: &Filter) -> bool {
    let Some(row_value) = row.get(&filter.column) else {
        return false;
    };
    match filter.op {
        FilterOp::Contains => match (row_value.as_str(), filter.value.as_str()) {
            (Some(a), Some(b)) => a.contains(b),
            _ => false,
        },
        op => match compare_values(row_value, &filter.value) {
            None => false,
            Some(ord) => match op {
                FilterOp::Eq => ord == Ordering::Equal,
                FilterOp::Ne => ord != Ordering::Equal,
                FilterOp::Gt => ord == Ordering::Greater,
                FilterOp::Ge => ord != Ordering::Less,
                FilterOp::Lt => ord == Ordering::Less,
                FilterOp::Le => ord != Ordering::Greater,
                FilterOp::Contains => false,
            },
        },
    }
}

/// 值比较：两侧均可转 f64 → 数值比较；均非数值 → 字符串字典序（布尔取 "true"/"false"）；
/// 一侧数值一侧非数值 → 类型不匹配（None）。
fn compare_values(row_value: &Value, target: &Value) -> Option<Ordering> {
    let rn = value_as_f64(row_value);
    let tn = value_as_f64(target);
    match (rn, tn) {
        (Some(a), Some(b)) => a.partial_cmp(&b),
        (Some(_), None) | (None, Some(_)) => None,
        (None, None) => {
            let rs = value_as_string(row_value)?;
            let ts = value_as_string(target)?;
            Some(rs.cmp(&ts))
        }
    }
}

/// 值 → f64：JSON 数值或数值字符串；布尔与 null 不参与数值比较。
fn value_as_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.parse::<f64>().ok(),
        _ => None,
    }
}

/// 值 → 字符串（字符串比较形态）：字符串原样；布尔取 "true"/"false"；数值/null 不参与。
fn value_as_string(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// 排序比较：固定类型序 null < boolean < number < string，保证混合类型排序确定性；
/// 缺失值视为 null（desc 时自然落到末尾）。
fn compare_for_order(a: &Row, b: &Row, column: &str) -> Ordering {
    let va = a.get(column).unwrap_or(&Value::Null);
    let vb = b.get(column).unwrap_or(&Value::Null);
    compare_order_values(va, vb)
}

/// 单值排序比较（固定类型序；null 最低；同类内：布尔 false<true、数值 f64 序、字符串字典序）。
fn compare_order_values(a: &Value, b: &Value) -> Ordering {
    let ta = type_tag(a);
    let tb = type_tag(b);
    if ta != tb {
        return ta.cmp(&tb);
    }
    match (a, b) {
        (Value::Null, Value::Null) => Ordering::Equal,
        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
        (Value::Number(x), Value::Number(y)) => {
            let fx = x.as_f64().unwrap_or(f64::MIN_POSITIVE);
            let fy = y.as_f64().unwrap_or(f64::MIN_POSITIVE);
            fx.partial_cmp(&fy).unwrap_or(Ordering::Equal)
        }
        (Value::String(x), Value::String(y)) => x.cmp(y),
        _ => Ordering::Equal,
    }
}

/// 类型标签：null=0 < boolean=1 < number=2 < string=3（计划 03 固定序）。
fn type_tag(value: &Value) -> u8 {
    match value {
        Value::Null => 0,
        Value::Bool(_) => 1,
        Value::Number(_) => 2,
        Value::String(_) => 3,
        // 行表示不含对象/数组形态，兜底排最后
        _ => 4,
    }
}

/// 结果集列名：按行内键的首次出现顺序收集（保持原表列序）。
fn collect_columns(rows: &[Row]) -> Vec<String> {
    let mut columns: Vec<String> = Vec::new();
    for row in rows {
        for key in row.keys() {
            if !columns.contains(key) {
                columns.push(key.clone());
            }
        }
    }
    columns
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(v: serde_json::Value) -> Row {
        serde_json::from_value(v).expect("row")
    }

    fn rows() -> Vec<Row> {
        vec![
            row(json!({"product": "A", "amount": 120.5, "region": "east"})),
            row(json!({"product": "B", "amount": 89.9, "region": "west"})),
            row(json!({"product": "C", "amount": 300, "region": "east"})),
            row(json!({"product": "D", "amount": null, "region": "north"})),
        ]
    }

    /// 过滤：数值比较、字符串字典序、Contains、类型不匹配静默出局
    #[test]
    fn test_query_filters() {
        let rows = rows();

        // 数值 Gt：120.5 与 300 命中，null 行不命中
        let plan = QueryPlan {
            filters: vec![Filter {
                column: "amount".to_string(),
                op: FilterOp::Gt,
                value: json!(100),
            }],
            order_by: None,
            limit: 50,
            offset: 0,
        };
        let result = query(&rows, &plan).expect("query");
        assert_eq!(result.total_matched, 2);

        // Contains：region 含 "ea"
        let plan = QueryPlan {
            filters: vec![Filter {
                column: "region".to_string(),
                op: FilterOp::Contains,
                value: json!("ea"),
            }],
            order_by: None,
            limit: 50,
            offset: 0,
        };
        let result = query(&rows, &plan).expect("query");
        assert_eq!(result.total_matched, 2);

        // 数值目标 vs 文本行值：类型不匹配 → 全部出局
        let plan = QueryPlan {
            filters: vec![Filter {
                column: "product".to_string(),
                op: FilterOp::Gt,
                value: json!(1),
            }],
            order_by: None,
            limit: 50,
            offset: 0,
        };
        let result = query(&rows, &plan).expect("query");
        assert_eq!(result.total_matched, 0);
    }

    /// 排序：混合类型固定序（null < boolean < number < string）；desc 翻转
    #[test]
    fn test_query_order_fixed_type_order() {
        let rows = vec![
            row(json!({"v": "s"})),
            row(json!({"v": null})),
            row(json!({"v": true})),
            row(json!({"v": 5})),
            row(json!({})),
        ];
        let plan = QueryPlan {
            filters: vec![],
            order_by: Some(OrderBy {
                column: "v".to_string(),
                desc: false,
            }),
            limit: 50,
            offset: 0,
        };
        let result = query(&rows, &plan).expect("query");
        let tags: Vec<u8> = result
            .rows
            .iter()
            .map(|r| type_tag(r.get("v").unwrap_or(&Value::Null)))
            .collect();
        assert_eq!(tags, vec![0, 0, 1, 2, 3]);
    }

    /// 分页：total_matched 为过滤后总行数，truncated 标记截断
    #[test]
    fn test_query_paging_metadata() {
        let rows = rows();
        let plan = QueryPlan {
            filters: vec![],
            order_by: None,
            limit: 2,
            offset: 0,
        };
        let result = query(&rows, &plan).expect("query");
        assert_eq!(result.total_matched, 4);
        assert_eq!(result.rows.len(), 2);
        assert!(result.truncated);
        assert_eq!(result.columns, vec!["product", "amount", "region"]);
    }

    /// 未知列名（filter / order_by）→ InvalidArgs
    #[test]
    fn test_query_unknown_column_is_invalid_args() {
        let rows = rows();
        let plan = QueryPlan {
            filters: vec![Filter {
                column: "nope".to_string(),
                op: FilterOp::Eq,
                value: json!(1),
            }],
            order_by: None,
            limit: 50,
            offset: 0,
        };
        assert!(matches!(query(&rows, &plan), Err(AppError::InvalidArgs(_))));

        let plan = QueryPlan {
            filters: vec![],
            order_by: Some(OrderBy {
                column: "nope".to_string(),
                desc: false,
            }),
            limit: 50,
            offset: 0,
        };
        assert!(matches!(query(&rows, &plan), Err(AppError::InvalidArgs(_))));
    }

    /// limit 下限 0 / 超上限 → InvalidArgs；preview 同口径
    #[test]
    fn test_query_and_preview_limit_bounds() {
        let rows = rows();
        let mut plan = QueryPlan {
            filters: vec![],
            order_by: None,
            limit: 0,
            offset: 0,
        };
        assert!(matches!(query(&rows, &plan), Err(AppError::InvalidArgs(_))));

        plan.limit = MAX_QUERY_LIMIT + 1;
        assert!(matches!(query(&rows, &plan), Err(AppError::InvalidArgs(_))));

        let result = preview(&rows, MAX_PREVIEW_LIMIT + 1).expect_err("must fail");
        assert!(matches!(result, AppError::InvalidArgs(_)));
        assert!(matches!(preview(&rows, 0), Err(AppError::InvalidArgs(_))));

        let result = preview(&rows, 2).expect("preview");
        assert_eq!(result.rows.len(), 2);
        assert_eq!(result.total_matched, 4);
        assert!(result.truncated);
    }
}

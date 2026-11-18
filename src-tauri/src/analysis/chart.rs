// analysis/chart.rs：图表配置生成（group by 维度列 → 逐度量聚合 → top N）。
// 输出「已聚合的数据 + encodings」而非仅图表意图：聚合计算留在 Rust 侧，
// 前端拿到即可渲染，模型只需描述意图（计划 04 要点 3）。
// 聚合字段名固定 `<列名>_<agg>`，保证 encodings 引用与 data 数组键强一致（计划 04 要点 4）。

use std::collections::HashMap;

use serde::Deserialize;
use serde_json::{json, Map, Value};

use crate::analysis::describe::canonical_key;
use crate::shared::error::AppError;

/// 图表结果组数默认值与上限（按第一个度量降序取 top N）
pub const DEFAULT_CHART_LIMIT: usize = 20;
pub const MAX_CHART_LIMIT: usize = 200;

/// ChartSpec.limit 的 serde 默认值
pub fn default_chart_limit() -> usize {
    DEFAULT_CHART_LIMIT
}

/// 图表类型
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChartType {
    Bar,
    Line,
    Pie,
    Scatter,
}

/// 聚合方式
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Agg {
    Sum,
    Count,
    Avg,
    Min,
    Max,
}

impl Agg {
    /// 聚合字段名后缀（小写），与前端 encodings 引用强一致
    pub fn suffix(self) -> &'static str {
        match self {
            Agg::Sum => "sum",
            Agg::Count => "count",
            Agg::Avg => "avg",
            Agg::Min => "min",
            Agg::Max => "max",
        }
    }
}

/// 度量：对某列做某聚合（Count 忽略列值本身，仅计数）
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Measure {
    pub column: String,
    pub agg: Agg,
}

/// 图表规格：维度列 + 度量组（模型从问数意图中归纳）
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChartSpec {
    pub chart_type: ChartType,
    #[serde(default)]
    pub title: String,
    /// 维度列（group by 的键；x 轴 / 类别）
    pub dimension: String,
    pub measures: Vec<Measure>,
    /// 结果组数上限（默认 20，最大 200，按第一个度量降序取 top N）
    #[serde(default = "default_chart_limit")]
    pub limit: usize,
}

/// 图表配置生成：group by 维度列 → 逐度量聚合 → top N → 组装项目自定义配置 JSON。
/// 输出结构（前端图表渲染契约雏形，契约登记见 spec/analysis-contract.md）：
/// { "type": "bar", "title": "…",
///   "data": [ { "<维度列>": 值, "<列名>_<agg>": 数值, … }, … ],
///   "encodings": { "x": "<维度列>", "y": ["<列名>_<agg>", …] } }
///
/// 校验：维度列 / 度量列不存在 → `AppError::InvalidArgs`；limit 超 200 → `AppError::InvalidArgs`。
/// 维度值为 null 的行不参与分组；数值聚合忽略组内非数值（坏值静默出局，与查询语义同向）。
pub fn gen_chart_config(spec: &ChartSpec, rows: &[Map<String, Value>]) -> Result<Value, AppError> {
    if spec.limit > MAX_CHART_LIMIT {
        return Err(AppError::InvalidArgs(format!(
            "limit 超过上限 {MAX_CHART_LIMIT}"
        )));
    }
    if spec.measures.is_empty() {
        return Err(AppError::InvalidArgs("measures 不能为空".to_string()));
    }
    let known: Vec<&str> = rows.iter().flat_map(|r| r.keys().map(|k| k.as_str())).collect();
    let mut referenced: Vec<&str> = vec![spec.dimension.as_str()];
    referenced.extend(spec.measures.iter().map(|m| m.column.as_str()));
    for column in referenced {
        if !known.contains(&column) {
            return Err(AppError::InvalidArgs(format!("未知列名: {column}")));
        }
    }

    // group by 维度值 → 组内行集合（serde_json::Value 未实现 Ord，用规范化键索引分组）
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut groups: Vec<(Value, Vec<&Map<String, Value>>)> = Vec::new();
    for row in rows {
        let Some(dim) = row.get(&spec.dimension) else {
            continue;
        };
        if dim.is_null() {
            continue;
        }
        let idx = match index.get(&canonical_key(dim)) {
            Some(&idx) => idx,
            None => {
                groups.push((dim.clone(), Vec::new()));
                let idx = groups.len() - 1;
                index.insert(canonical_key(dim), idx);
                idx
            }
        };
        groups[idx].1.push(row);
    }

    // 逐度量聚合：`<列名>_<agg>` 字段名固定在生成侧（计划 04 要点 4）
    let measure_names: Vec<String> = spec
        .measures
        .iter()
        .map(|m| format!("{}_{}", m.column, m.agg.suffix()))
        .collect();
    let mut aggregated: Vec<(Value, Map<String, Value>)> = groups
        .into_iter()
        .map(|(dim_key, group_rows)| {
            let mut item = Map::new();
            item.insert(spec.dimension.clone(), dim_key);
            for (measure, name) in spec.measures.iter().zip(&measure_names) {
                item.insert(name.clone(), Value::from(aggregate(measure, &group_rows)));
            }
            (item[&spec.dimension].clone(), item)
        })
        .collect();

    // top N：按第一个度量降序（展示最大/最重要的 N 组，超出丢弃不合并 other，计划 04 要点 5）；
    // 同值按维度值字典序保证确定性。
    let first_measure = measure_names
        .first()
        .cloned()
        .unwrap_or_default();
    aggregated.sort_by(|a, b| {
        let va = a.1.get(&first_measure).and_then(Value::as_f64);
        let vb = b.1.get(&first_measure).and_then(Value::as_f64);
        vb.partial_cmp(&va)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| canonical_key(&a.0).cmp(&canonical_key(&b.0)))
    });
    aggregated.truncate(spec.limit);

    let type_str = match spec.chart_type {
        ChartType::Bar => "bar",
        ChartType::Line => "line",
        ChartType::Pie => "pie",
        ChartType::Scatter => "scatter",
    };
    let data: Vec<Value> = aggregated.into_iter().map(|(_, item)| Value::Object(item)).collect();
    Ok(json!({
        "type": type_str,
        "title": spec.title,
        "data": data,
        "encodings": {
            "x": spec.dimension,
            "y": measure_names,
        }
    }))
}

/// 单个度量在组内的聚合计算：Count 仅计数；Sum/Avg/Min/Max 取组内数值，
/// 无数值时 Sum/Count 为 0、Avg 为 0、Min/Max 为 0（坏值静默出局）。
fn aggregate(measure: &Measure, group_rows: &[&Map<String, Value>]) -> f64 {
    match measure.agg {
        Agg::Count => group_rows.len() as f64,
        _ => {
            let values: Vec<f64> = group_rows
                .iter()
                .filter_map(|row| row.get(&measure.column))
                .filter_map(|v| match v {
                    Value::Number(n) => n.as_f64(),
                    _ => None,
                })
                .collect();
            if values.is_empty() {
                return 0.0;
            }
            match measure.agg {
                Agg::Sum => values.iter().sum(),
                Agg::Avg => values.iter().sum::<f64>() / values.len() as f64,
                Agg::Min => values.iter().cloned().fold(f64::INFINITY, f64::min),
                Agg::Max => values.iter().cloned().fold(f64::NEG_INFINITY, f64::max),
                // Count 已在外层处理，此分支不可达，兜底 0
                Agg::Count => 0.0,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(v: serde_json::Value) -> Map<String, Value> {
        serde_json::from_value(v).expect("row")
    }

    fn spec(chart_type: ChartType, dimension: &str, measures: Vec<Measure>) -> ChartSpec {
        ChartSpec {
            chart_type,
            title: "测试图".to_string(),
            dimension: dimension.to_string(),
            measures,
            limit: DEFAULT_CHART_LIMIT,
        }
    }

    /// group by 聚合 + 字段名 `<列名>_<agg>` + encodings 结构
    #[test]
    fn test_gen_chart_config_groups_and_encodings() {
        let rows: Vec<_> = vec![
            row(json!({"region": "east", "sales": 100})),
            row(json!({"region": "west", "sales": 50})),
            row(json!({"region": "east", "sales": 40})),
            row(json!({"region": null, "sales": 999})),
        ]
        .into_iter()
        .collect();
        let s = spec(
            ChartType::Bar,
            "region",
            vec![
                Measure { column: "sales".to_string(), agg: Agg::Sum },
                Measure { column: "sales".to_string(), agg: Agg::Count },
            ],
        );
        let config = gen_chart_config(&s, &rows).expect("config");
        assert_eq!(config["type"], json!("bar"));
        assert_eq!(config["encodings"]["x"], json!("region"));
        assert_eq!(config["encodings"]["y"], json!(["sales_sum", "sales_count"]));

        let data = config["data"].as_array().expect("data");
        assert_eq!(data.len(), 2); // 维度 null 的行不参与分组
        // 按第一个度量（sales_sum）降序：east(140) 在前
        assert_eq!(data[0]["region"], json!("east"));
        assert_eq!(data[0]["sales_sum"], json!(140.0));
        assert_eq!(data[0]["sales_count"], json!(2.0));
        assert_eq!(data[1]["sales_sum"], json!(50.0));
    }

    /// top N 截断：按第一个度量降序取 limit 条
    #[test]
    fn test_gen_chart_config_limit_truncation() {
        let rows: Vec<_> = vec![
            row(json!({"r": "a", "v": 1})),
            row(json!({"r": "b", "v": 9})),
            row(json!({"r": "c", "v": 5})),
        ]
        .into_iter()
        .collect();
        let mut s = spec(ChartType::Bar, "r", vec![Measure { column: "v".to_string(), agg: Agg::Avg }]);
        s.limit = 2;
        let config = gen_chart_config(&s, &rows).expect("config");
        let data = config["data"].as_array().expect("data");
        assert_eq!(data.len(), 2);
        assert_eq!(data[0]["r"], json!("b"));
        assert_eq!(data[1]["r"], json!("c"));
    }

    /// 未知维度列 / 度量列 / 空 measures / limit 超界 → InvalidArgs
    #[test]
    fn test_gen_chart_config_validations() {
        let rows: Vec<_> = vec![row(json!({"r": "a", "v": 1}))].into_iter().collect();
        let s = spec(ChartType::Pie, "nope", vec![Measure { column: "v".to_string(), agg: Agg::Sum }]);
        assert!(matches!(gen_chart_config(&s, &rows), Err(AppError::InvalidArgs(_))));

        let s = spec(ChartType::Pie, "r", vec![Measure { column: "nope".to_string(), agg: Agg::Sum }]);
        assert!(matches!(gen_chart_config(&s, &rows), Err(AppError::InvalidArgs(_))));

        let s = spec(ChartType::Pie, "r", vec![]);
        assert!(matches!(gen_chart_config(&s, &rows), Err(AppError::InvalidArgs(_))));

        let mut s = spec(ChartType::Pie, "r", vec![Measure { column: "v".to_string(), agg: Agg::Sum }]);
        s.limit = MAX_CHART_LIMIT + 1;
        assert!(matches!(gen_chart_config(&s, &rows), Err(AppError::InvalidArgs(_))));
    }
}

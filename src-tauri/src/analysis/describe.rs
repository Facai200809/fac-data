// analysis/describe.rs：列级描述统计（数值 / 分类两形态）。
// 职责：数值列输出六数概括 + 均值标准差；分类列输出 unique + top10。
// 输入的 ColumnDesc 由工具层从 data::ColumnSchema 转换而来（类型用小写字符串镜像，
// analysis 不依赖 data——同层禁互依红线，见计划 04 要点 1）。

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::shared::error::AppError;

/// 频次 top 返回条数
pub const TOP_VALUES_LIMIT: usize = 10;

/// 输入列描述：由工具层从 data::ColumnSchema 转换而来（analysis 不依赖 data，见计划 04 要点 1）
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnDesc {
    pub name: String,
    /// "text" | "integer" | "float" | "boolean" | "datetime" | "unknown"（data::ColumnType 的小写镜像）
    pub ty: String,
}

/// 数值列统计：六数概括 + 均值 + 样本标准差（n-1；n<2 时为 0）
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NumericStats {
    pub mean: f64,
    pub std: f64,
    pub min: f64,
    pub max: f64,
    pub q1: f64,
    pub median: f64,
    pub q3: f64,
}

/// 分类频次项
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TopValue {
    pub value: Value,
    pub count: u64,
}

/// 分类列统计：unique + 频次 top 10（降序，同频按值字典序）
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoricalStats {
    pub unique: u64,
    pub top: Vec<TopValue>,
}

/// 统计形态：integer/float → Numeric；其余 → Categorical（boolean 取值天然有限、
/// datetime 首包不做日期运算，均归分类形态，见计划 04 要点 2）
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StatKind {
    Numeric,
    Categorical,
}

/// 单列统计结果
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnStats {
    pub column: String,
    pub kind: StatKind,
    /// 非空值计数
    pub count: u64,
    /// 空值计数（含行内缺键）
    pub missing: u64,
    pub numeric: Option<NumericStats>,
    pub categorical: Option<CategoricalStats>,
}

/// 描述统计：integer/float 列 → Numeric 形态；其余（text/boolean/datetime/unknown）→ Categorical 形态。
/// rows 为 serde_json 对象行（与 data::Row 同构，见计划 02 要点 3）。
/// 引用不存在的列名 → `AppError::InvalidArgs`（模型参数错误必须反馈，静默空结果会误导）。
pub fn describe(
    columns: &[ColumnDesc],
    rows: &[serde_json::Map<String, Value>],
) -> Result<Vec<ColumnStats>, AppError> {
    let known: Vec<&str> = rows.iter().flat_map(|r| r.keys().map(|k| k.as_str())).collect();
    for column in columns {
        if !known.contains(&column.name.as_str()) {
            return Err(AppError::InvalidArgs(format!(
                "未知列名: {}",
                column.name
            )));
        }
    }
    Ok(columns.iter().map(|c| describe_column(c, rows)).collect())
}

/// 单列统计：按形态分派数值 / 分类计算。
fn describe_column(column: &ColumnDesc, rows: &[serde_json::Map<String, Value>]) -> ColumnStats {
    let mut count = 0u64;
    let mut missing = 0u64;
    let mut numeric_values: Vec<f64> = Vec::new();
    // serde_json::Value 未实现 Ord，频次分组用规范化字符串键 + 首次出现的原值
    let mut frequency: HashMap<String, (Value, u64)> = HashMap::new();
    let is_numeric = column.ty == "integer" || column.ty == "float";
    for row in rows {
        match row.get(&column.name) {
            Some(v) if !v.is_null() => {
                count += 1;
                // 数值列只收集数值集合；分类列才做频次分组（数值形态不需要）
                if is_numeric {
                    numeric_values.extend(value_as_f64(v));
                } else {
                    let entry = frequency
                        .entry(canonical_key(v))
                        .or_insert_with(|| (v.clone(), 0));
                    entry.1 += 1;
                }
            }
            _ => missing += 1,
        }
    }
    if is_numeric {
        ColumnStats {
            column: column.name.clone(),
            kind: StatKind::Numeric,
            count,
            missing,
            numeric: Some(numeric_stats(&numeric_values)),
            categorical: None,
        }
    } else {
        ColumnStats {
            column: column.name.clone(),
            kind: StatKind::Categorical,
            count,
            missing,
            numeric: None,
            categorical: Some(categorical_stats(&frequency)),
        }
    }
}

/// 值 → f64（仅 JSON 数值形态参与统计）
fn value_as_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        _ => None,
    }
}

/// JSON 值的规范化分组键：带类型前缀，避免字符串 "3" 与数值 3 被误合并（同组内用于去重与排序）。
pub(crate) fn canonical_key(value: &Value) -> String {
    match value {
        Value::String(s) => format!("s:{s}"),
        Value::Bool(b) => format!("b:{b}"),
        Value::Number(n) => format!("n:{n}"),
        _ => format!("o:{value}"),
    }
}

/// 数值统计：均值 + 样本标准差（n-1）+ 排序后分位数（线性插值法）。
fn numeric_stats(values: &[f64]) -> NumericStats {
    if values.is_empty() {
        return NumericStats {
            mean: 0.0,
            std: 0.0,
            min: 0.0,
            max: 0.0,
            q1: 0.0,
            median: 0.0,
            q3: 0.0,
        };
    }
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    let std = if values.len() < 2 {
        0.0
    } else {
        let sq_sum: f64 = values.iter().map(|v| (v - mean).powi(2)).sum();
        (sq_sum / (values.len() - 1) as f64).sqrt()
    };
    let mut sorted: Vec<f64> = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    NumericStats {
        mean,
        std,
        min: sorted[0],
        max: sorted[sorted.len() - 1],
        q1: quantile(&sorted, 0.25),
        median: quantile(&sorted, 0.5),
        q3: quantile(&sorted, 0.75),
    }
}

/// 排序后分位数（线性插值）：p ∈ [0,1]，idx = p*(n-1)，相邻两项按小数部分插值。
fn quantile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = p * (sorted.len() - 1) as f64;
    let lo = idx.floor() as usize;
    let hi = (lo + 1).min(sorted.len() - 1);
    let frac = idx - lo as f64;
    sorted[lo] + frac * (sorted[hi] - sorted[lo])
}

/// 分类统计：unique 数 + 频次 top 10（降序，同频按值规范化键字典序）。
fn categorical_stats(frequency: &HashMap<String, (Value, u64)>) -> CategoricalStats {
    let mut entries: Vec<(&Value, u64)> =
        frequency.values().map(|(v, c)| (v, *c)).collect();
    entries.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| canonical_key(a.0).cmp(&canonical_key(b.0)))
    });
    let top = entries
        .into_iter()
        .take(TOP_VALUES_LIMIT)
        .map(|(value, count)| TopValue {
            value: value.clone(),
            count,
        })
        .collect();
    CategoricalStats {
        unique: frequency.len() as u64,
        top,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(v: serde_json::Value) -> serde_json::Map<String, Value> {
        serde_json::from_value(v).expect("row")
    }

    fn desc(name: &str, ty: &str) -> ColumnDesc {
        ColumnDesc {
            name: name.to_string(),
            ty: ty.to_string(),
        }
    }

    /// 数值列：均值 / 样本标准差 / 六数概括
    #[test]
    fn test_describe_numeric_column() {
        let rows: Vec<_> = vec![
            row(json!({"amount": 1.0})),
            row(json!({"amount": 2.0})),
            row(json!({"amount": 3.0})),
            row(json!({"amount": 4.0})),
            row(json!({"amount": null})),
        ]
        .into_iter()
        .collect();
        let stats = describe(&[desc("amount", "float")], &rows).expect("describe");
        assert_eq!(stats.len(), 1);
        let s = &stats[0];
        assert_eq!(s.count, 4);
        assert_eq!(s.missing, 1);
        let n = s.numeric.as_ref().expect("numeric");
        assert!((n.mean - 2.5).abs() < 1e-9);
        assert!((n.std - (5.0f64 / 3.0).sqrt()).abs() < 1e-9); // 样本方差 = 5/3（n-1）
        assert!((n.min - 1.0).abs() < 1e-9 && (n.max - 4.0).abs() < 1e-9);
        assert!((n.median - 2.5).abs() < 1e-9);
    }

    /// 分类列：unique + top10 降序（同频按值字典序）；boolean 归分类形态
    #[test]
    fn test_describe_categorical_column() {
        let rows: Vec<_> = vec![
            row(json!({"region": "east"})),
            row(json!({"region": "east"})),
            row(json!({"region": "west"})),
            row(json!({"region": null})),
        ]
        .into_iter()
        .collect();
        let stats = describe(&[desc("region", "text")], &rows).expect("describe");
        let c = stats[0].categorical.as_ref().expect("categorical");
        assert_eq!(c.unique, 2);
        assert_eq!(c.top.len(), 2);
        assert_eq!(c.top[0].value, json!("east"));
        assert_eq!(c.top[0].count, 2);
    }

    /// 未知列名 → InvalidArgs
    #[test]
    fn test_describe_unknown_column_is_invalid_args() {
        let rows: Vec<_> = vec![row(json!({"a": 1}))].into_iter().collect();
        let err = describe(&[desc("nope", "text")], &rows).expect_err("must fail");
        assert!(matches!(err, AppError::InvalidArgs(_)));
    }
}

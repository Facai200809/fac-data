// data/schema.rs：列 schema 取样推断。
// 职责：对统一行表示做列类型判定（整列可解析才收窄，否则放宽），
//       与 reader 的 CSV 列嗅探共用同一口径（计划 02 要点 4 / 计划 03 比较语义共用）。

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::data::reader::Row;

/// 每列类型推断取样的非空值上限
pub const SAMPLE_LIMIT: usize = 1000;

/// 列类型（解析产物的类型口径，查询比较与描述统计共用；
/// Deserialize 供 manifest.json 反序列化复用同一类型，计划 005 步骤 03）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ColumnType {
    Text,
    Integer,
    Float,
    Boolean,
    DateTime,
    Unknown,
}

/// 单列 schema：列名 + 推断类型（Deserialize/Clone 供 manifest TableEntry 复用）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnSchema {
    pub name: String,
    pub ty: ColumnType,
}

/// 列 schema 推断：按列取样（每列最多前 1000 个非空值）判定类型。
/// 判定顺序：Integer → Float → Boolean → DateTime → Text；整列无非空值 → Unknown。
/// 列名集合 = 所有行键的首次出现顺序（行内键集合可能不齐）。
pub fn inspect(rows: &[Row]) -> Vec<ColumnSchema> {
    let mut columns: Vec<String> = Vec::new();
    for row in rows {
        for key in row.keys() {
            if !columns.contains(key) {
                columns.push(key.clone());
            }
        }
    }
    columns
        .into_iter()
        .map(|name| {
            let ty = infer_column_type(&name, rows);
            ColumnSchema { name, ty }
        })
        .collect()
}

/// 单列类型判定（取样上限 SAMPLE_LIMIT 个非空值）。
fn infer_column_type(column: &str, rows: &[Row]) -> ColumnType {
    let mut seen = 0usize;
    let mut all_int = true;
    let mut all_float = true;
    let mut all_bool = true;
    let mut all_datetime = true;
    for row in rows {
        let Some(value) = row.get(column) else {
            continue;
        };
        if value.is_null() {
            continue;
        }
        seen += 1;
        if seen > SAMPLE_LIMIT {
            break;
        }
        all_int &= value_is_i64(value);
        all_float &= value_is_f64(value);
        all_bool &= value_is_boolish(value);
        all_datetime &= value_is_iso_datetime(value);
    }
    if seen == 0 {
        return ColumnType::Unknown;
    }
    if all_int {
        ColumnType::Integer
    } else if all_float {
        ColumnType::Float
    } else if all_bool {
        ColumnType::Boolean
    } else if all_datetime {
        ColumnType::DateTime
    } else {
        ColumnType::Text
    }
}

/// 值可判为整数：JSON 整数，或可解析 i64 的数值字符串（与 CSV 嗅探口径一致）
fn value_is_i64(value: &Value) -> bool {
    match value {
        Value::Number(n) => n.as_i64().is_some(),
        Value::String(s) => s.parse::<i64>().is_ok(),
        _ => false,
    }
}

/// 值可判为浮点：任意 JSON 数值，或可解析 f64 的数值字符串
fn value_is_f64(value: &Value) -> bool {
    match value {
        Value::Number(n) => n.as_f64().is_some(),
        Value::String(s) => s.parse::<f64>().is_ok(),
        _ => false,
    }
}

/// 值可判为布尔：JSON 布尔，或 "true"/"false" 字符串
fn value_is_boolish(value: &Value) -> bool {
    match value {
        Value::Bool(_) => true,
        Value::String(s) => s == "true" || s == "false",
        _ => false,
    }
}

/// 值可判为日期时间：显式 ISO 格式字符串（首包不做日期运算，解析来源仅限显式 ISO，计划 02 要点 6）
fn value_is_iso_datetime(value: &Value) -> bool {
    let Value::String(s) = value else {
        return false;
    };
    if chrono::DateTime::parse_from_rfc3339(s).is_ok() {
        return true;
    }
    const FORMATS: [&str; 3] = ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%d"];
    FORMATS.iter().any(|fmt| {
        chrono::NaiveDateTime::parse_from_str(s, fmt).is_ok()
            || chrono::NaiveDate::parse_from_str(s, fmt).is_ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// 类型推断：整列可解析才收窄；混合列放宽为 Text；空列 Unknown
    #[test]
    fn test_inspect_infers_column_types() {
        let rows = vec![
            serde_json::from_value::<Row>(json!({"i": 1, "f": 1.5, "b": "true", "d": "2026-01-15", "t": "x"}))
                .expect("row"),
            serde_json::from_value::<Row>(json!({"i": 2, "f": 2, "b": false, "d": "2026-01-16T08:00:00", "t": 3}))
                .expect("row"),
        ];
        let schemas = inspect(&rows);
        let by_name = |name: &str| {
            schemas
                .iter()
                .find(|s| s.name == name)
                .map(|s| s.ty)
                .expect("column")
        };
        assert_eq!(by_name("i"), ColumnType::Integer);
        assert_eq!(by_name("f"), ColumnType::Float);
        assert_eq!(by_name("b"), ColumnType::Boolean);
        assert_eq!(by_name("d"), ColumnType::DateTime);
        assert_eq!(by_name("t"), ColumnType::Text);
    }

    /// 列名集合按首次出现顺序收集，缺键行为 Null 参与判定
    #[test]
    fn test_inspect_collects_columns_in_order() {
        let rows = vec![
            serde_json::from_value::<Row>(json!({"a": 1})).expect("row"),
            serde_json::from_value::<Row>(json!({"a": 2, "c": "hi"})).expect("row"),
        ];
        let schemas = inspect(&rows);
        let names: Vec<&str> = schemas.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["a", "c"]);
    }

    /// 全空列 → Unknown
    #[test]
    fn test_inspect_all_null_column_is_unknown() {
        let rows = vec![serde_json::from_value::<Row>(json!({"a": null})).expect("row")];
        let schemas = inspect(&rows);
        assert_eq!(schemas[0].ty, ColumnType::Unknown);
    }
}

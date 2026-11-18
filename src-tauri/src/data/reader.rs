// data/reader.rs：三格式解析 → 统一行表示。
// 职责：把 Excel / CSV / JSON 数据文件读取为 serde_json 对象行集合（键 = 列名）。
// 行表示直接用 serde_json::Map（Row 别名）：类型跨模块通用，data/analysis 之间
// 不互相依赖（红线），agent 工具层直接以 Vec<Row> 搬运，转换零成本（见计划 02 要点 3）。

use std::io::{Read, Seek};
use std::path::Path;

use calamine::{open_workbook, Reader, SheetVisible};
use serde_json::Value;

use crate::data::datasource::{resolve, DataKind, MAX_SOURCE_BYTES};
use crate::data::schema::ColumnType;
use crate::shared::error::AppError;

/// 统一行表示：serde_json 对象（键 = 列名）
pub type Row = serde_json::Map<String, serde_json::Value>;

/// 读取数据源为行集合（一次性全量载入，受 MAX_SOURCE_BYTES 保护）。
/// 读前校验文件大小，超限 → `AppError::DataFormat`。
pub fn read_rows(workspace: &Path, source_id: &str) -> Result<Vec<Row>, AppError> {
    let path = resolve(workspace, source_id)?;
    let size = std::fs::metadata(&path)?.len();
    if size > MAX_SOURCE_BYTES {
        return Err(AppError::DataFormat(format!(
            "数据文件 {} 大小 {} 字节超过上限 {} MiB",
            source_id,
            size,
            MAX_SOURCE_BYTES / (1024 * 1024)
        )));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_string());
    let kind = ext
        .as_deref()
        .and_then(DataKind::from_extension)
        .ok_or_else(|| AppError::DataFormat(format!("不支持的数据文件格式: {source_id}")))?;
    match kind {
        DataKind::Excel => read_excel(&path),
        DataKind::Csv => read_csv(&path),
        DataKind::Json => read_json(&path),
    }
}

// ─────────────────────────── Excel ───────────────────────────

/// Excel（xlsx/xls）：取第一个可见 sheet，首行为表头，逐行转换为 Row。
fn read_excel(path: &Path) -> Result<Vec<Row>, AppError> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "xls" => {
            let mut wb: calamine::Xls<_> = open_workbook(path)
                .map_err(|e| AppError::DataFormat(format!("Excel 打开失败: {e:?}")))?;
            excel_rows_from(&mut wb)
        }
        _ => {
            let mut wb: calamine::Xlsx<_> = open_workbook(path)
                .map_err(|e| AppError::DataFormat(format!("Excel 打开失败: {e:?}")))?;
            excel_rows_from(&mut wb)
        }
    }
}

/// 从已打开的工作簿读取第一个可见 sheet 并转换为行集合。
fn excel_rows_from<RS, R>(wb: &mut R) -> Result<Vec<Row>, AppError>
where
    R: Reader<RS>,
    RS: Read + Seek,
{
    let sheet = wb
        .sheets_metadata()
        .iter()
        .find(|s| s.visible == SheetVisible::Visible)
        .map(|s| s.name.clone())
        .ok_or_else(|| AppError::DataFormat("Excel 文件中没有可见工作表".to_string()))?;
    let range = wb
        .worksheet_range(&sheet)
        .map_err(|e| AppError::DataFormat(format!("Excel 读取失败: {e:?}")))?;
    let mut rows_iter = range.rows();
    let first = rows_iter
        .next()
        .ok_or_else(|| AppError::DataFormat("Excel 工作表为空".to_string()))?;
    let headers: Vec<String> = first
        .iter()
        .enumerate()
        .map(|(i, cell)| {
            let name = excel_cell_display(cell);
            if name.is_empty() {
                format!("col_{}", i + 1)
            } else {
                name
            }
        })
        .collect();
    let mut rows = Vec::new();
    for values in rows_iter {
        let mut row = Row::new();
        for (i, header) in headers.iter().enumerate() {
            let cell = values.get(i).unwrap_or(&calamine::Data::Empty);
            row.insert(header.clone(), excel_cell_to_value(cell));
        }
        rows.push(row);
    }
    Ok(rows)
}

/// Excel 单元格的表头展示文本（空单元格 → 空串）。
fn excel_cell_display(cell: &calamine::Data) -> String {
    match cell {
        calamine::Data::String(s) => s.clone(),
        calamine::Data::Int(i) => i.to_string(),
        calamine::Data::Float(f) => f.to_string(),
        calamine::Data::Bool(b) => b.to_string(),
        calamine::Data::DateTimeIso(s) | calamine::Data::DurationIso(s) => s.clone(),
        calamine::Data::DateTime(dt) => dt.as_f64().to_string(),
        _ => String::new(),
    }
}

/// Excel 单元格 → JSON Value：数值保 number、日期时间转 ISO 字符串、其余 to string、空值 Null。
fn excel_cell_to_value(cell: &calamine::Data) -> Value {
    match cell {
        calamine::Data::Empty | calamine::Data::Error(_) => Value::Null,
        calamine::Data::String(s) => Value::String(s.clone()),
        calamine::Data::Bool(b) => Value::Bool(*b),
        calamine::Data::Int(i) => Value::from(*i),
        calamine::Data::Float(f) => float_to_value(*f),
        calamine::Data::DateTimeIso(s) | calamine::Data::DurationIso(s) => Value::String(s.clone()),
        // 日期统一字符串化（ISO 8601）：首包不做日期类型运算，口径简单且模型可读（计划 02 要点 6）
        calamine::Data::DateTime(dt) => dt
            .as_datetime()
            .map(|ndt| Value::String(ndt.to_string()))
            .unwrap_or_else(|| float_to_value(dt.as_f64())),
    }
}

/// 浮点数 → JSON 数值：无小数部分且量级在 i64 安全范围内时收敛为整数（如 Excel 的 3.0 → 3）。
fn float_to_value(f: f64) -> Value {
    if f.is_finite() && f.fract() == 0.0 && f.abs() <= 9_007_199_254_740_991.0 {
        Value::from(f as i64)
    } else {
        serde_json::Number::from_f64(f)
            .map(Value::Number)
            .unwrap_or(Value::Null)
    }
}

// ─────────────────────────── CSV ───────────────────────────

/// CSV：首行为表头；字段全字符串读入，随后按列嗅探强转（保证整列类型一致，计划 02 要点 4）。
fn read_csv(path: &Path) -> Result<Vec<Row>, AppError> {
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(true)
        .flexible(true)
        .from_path(path)
        .map_err(|e| AppError::DataFormat(format!("CSV 打开失败: {e}")))?;
    let headers: Vec<String> = reader
        .headers()
        .map_err(|e| AppError::DataFormat(format!("CSV 读取表头失败: {e}")))?
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let name = h.trim().to_string();
            if name.is_empty() {
                format!("col_{}", i + 1)
            } else {
                name
            }
        })
        .collect();
    let mut rows = Vec::new();
    for record in reader.records() {
        let record =
            record.map_err(|e| AppError::DataFormat(format!("CSV 解析失败: {e}")))?;
        let mut row = Row::new();
        for (i, header) in headers.iter().enumerate() {
            // 字段值保留原始文本（不做 trim，空格可能是数据语义）；仅空串归 Null
            let field = record.get(i).unwrap_or_default();
            let value = if field.is_empty() {
                Value::Null
            } else {
                Value::String(field.to_string())
            };
            row.insert(header.clone(), value);
        }
        rows.push(row);
    }
    infer_csv_column_types(&mut rows);
    Ok(rows)
}

/// CSV 列级嗅探强转：整列非空值均可解析 i64 → Integer；均可解析 f64 → Float；
/// 均为 "true"/"false" → Boolean；否则保留 Text。空值保持 Null。
fn infer_csv_column_types(rows: &mut [Row]) {
    if rows.is_empty() {
        return;
    }
    let columns: Vec<String> = rows[0].keys().cloned().collect();
    for column in columns {
        let kind = csv_column_kind(&column, rows);
        for row in rows.iter_mut() {
            let Some(value) = row.get_mut(&column) else {
                continue;
            };
            let Value::String(s) = value else {
                continue;
            };
            *value = match kind {
                ColumnType::Integer => Value::from(s.parse::<i64>().unwrap_or(0)),
                ColumnType::Float => serde_json::Number::from_f64(s.parse::<f64>().unwrap_or(0.0))
                    .map(Value::Number)
                    .unwrap_or(Value::Null),
                ColumnType::Boolean => Value::Bool(s == "true"),
                _ => Value::String(s.clone()),
            };
        }
    }
}

/// 判定单列的嗅探结果类型（口径与 schema::inspect 一致：整列可解析才收窄）。
fn csv_column_kind(column: &str, rows: &[Row]) -> ColumnType {
    let mut all_int = true;
    let mut all_float = true;
    let mut all_bool = true;
    let mut seen = false;
    for row in rows {
        let Some(Value::String(s)) = row.get(column) else {
            continue;
        };
        seen = true;
        all_int &= s.parse::<i64>().is_ok();
        all_float &= s.parse::<f64>().is_ok();
        all_bool &= s == "true" || s == "false";
    }
    if !seen {
        return ColumnType::Text;
    }
    if all_int {
        ColumnType::Integer
    } else if all_float {
        ColumnType::Float
    } else if all_bool {
        ColumnType::Boolean
    } else {
        ColumnType::Text
    }
}

// ─────────────────────────── JSON ───────────────────────────

/// JSON：顶层 array of objects，或 NDJSON（逐行一个对象，空行跳过）。
/// 非 array/NDJSON 结构 → `AppError::DataFormat`。
fn read_json(path: &Path) -> Result<Vec<Row>, AppError> {
    let content = std::fs::read_to_string(path)
        .map_err(|e| AppError::DataFormat(format!("JSON 读取失败: {e}")))?;
    if let Ok(items) = serde_json::from_str::<Vec<Value>>(&content) {
        return json_items_to_rows(items);
    }
    let mut rows = Vec::new();
    for (line_no, line) in content.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let value: Value = serde_json::from_str(line).map_err(|e| {
            AppError::DataFormat(format!("JSON 第 {} 行解析失败: {e}", line_no + 1))
        })?;
        match value {
            Value::Object(row) => rows.push(row),
            _ => {
                return Err(AppError::DataFormat(
                    "NDJSON 每行必须是一个 JSON 对象".to_string(),
                ));
            }
        }
    }
    if rows.is_empty() {
        return Err(AppError::DataFormat(
            "JSON 内容既不是对象数组也不是 NDJSON".to_string(),
        ));
    }
    Ok(rows)
}

/// 顶层数组元素必须都是对象；非对象元素 → `AppError::DataFormat`。
fn json_items_to_rows(items: Vec<Value>) -> Result<Vec<Row>, AppError> {
    let mut rows = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Value::Object(row) => rows.push(row),
            _ => {
                return Err(AppError::DataFormat(
                    "JSON 顶层数组的每个元素必须是对象".to_string(),
                ));
            }
        }
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// CSV：首行表头 + 列级嗅探（数值列收敛为 number，布尔列收敛为 bool，文本列保留）
    #[test]
    fn test_read_csv_sniffs_column_types() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("sales.csv");
        std::fs::write(
            &path,
            "product,amount,qty,active\nA,120.5,3,true\nB,89.9,10,false\nC,45,2,\n",
        )
        .expect("write");
        let rows = read_csv(&path).expect("read");
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0]["product"], json!("A"));
        assert_eq!(rows[0]["amount"], json!(120.5));
        assert_eq!(rows[1]["qty"], json!(10));
        assert_eq!(rows[0]["active"], json!(true));
        assert_eq!(rows[2]["active"], Value::Null);
    }

    /// CSV：字段值保留原始空格（不做 trim，空格属数据语义），空串归 Null
    #[test]
    fn test_read_csv_preserves_field_whitespace() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("pad.csv");
        std::fs::write(&path, "a,b\n x ,\n").expect("write");
        let rows = read_csv(&path).expect("read");
        assert_eq!(rows[0]["a"], json!(" x "));
        assert_eq!(rows[0]["b"], Value::Null);
    }

    /// JSON：顶层对象数组解析
    #[test]
    fn test_read_json_array_of_objects() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("people.json");
        std::fs::write(&path, r#"[{"name":"a","age":1},{"name":"b","age":2}]"#).expect("write");
        let rows = read_json(&path).expect("read");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1]["age"], json!(2));
    }

    /// JSON：NDJSON 逐行对象，空行跳过
    #[test]
    fn test_read_json_ndjson() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("logs.ndjson");
        std::fs::write(&path, "{\"k\":1}\n\n{\"k\":2}\n").expect("write");
        let rows = read_json(&path).expect("read");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1]["k"], json!(2));
    }

    /// JSON：非对象数组元素 / 非对象 NDJSON 行 / 完全非法结构 → DataFormat
    #[test]
    fn test_read_json_rejects_invalid_shapes() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let p1 = tmp.path().join("bad1.json");
        std::fs::write(&p1, "[1,2]").expect("write");
        assert!(matches!(read_json(&p1), Err(AppError::DataFormat(_))));

        let p2 = tmp.path().join("bad2.json");
        std::fs::write(&p2, "\"hello\"").expect("write");
        assert!(matches!(read_json(&p2), Err(AppError::DataFormat(_))));
    }

    /// read_rows：id 反解经 resolve（不存在 → NotFound）
    #[test]
    fn test_read_rows_resolves_and_reports_missing() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let err = read_rows(tmp.path(), "nope.csv").expect_err("must fail");
        assert!(matches!(err, AppError::NotFound(_)));
    }
}

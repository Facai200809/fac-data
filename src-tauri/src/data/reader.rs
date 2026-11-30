// data/reader.rs：Excel 兜底解析器（ADR-011 收敛后职责）。
// 职责：把 xlsx/xls 工作簿读取为统一行表示（Row 别名 = serde_json 对象）。
// csv/json 走 DuckDB 原生 reader（import.rs），xlsx/xls 因 bundled 构建不含 excel 扩展
// 统一经 calamine 解析后写入（导入管道唯一兜底路径）。

use std::io::{Read, Seek};
use std::path::Path;

use calamine::{open_workbook, Reader, SheetVisible};
use serde_json::Value;

use crate::shared::error::AppError;

/// 统一行表示：serde_json 对象（键 = 列名）；warehouse 读网关 / import / schema 推断共用
pub type Row = serde_json::Map<String, serde_json::Value>;

/// Excel 工作簿（xlsx/xls）→ 行集合：`sheet` 指定工作表名，缺省取第一个可见 sheet；
/// 首行为表头（空表头补 col_N），逐行转换为 Row（数值保 number、日期转 ISO 字符串、空值 Null）。
pub fn read_xls_rows(path: &Path, sheet: Option<&str>) -> Result<Vec<Row>, AppError> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "xls" => {
            let mut wb: calamine::Xls<_> =
                open_workbook(path).map_err(|e| AppError::DataFormat(format!("Excel 打开失败: {e:?}")))?;
            excel_rows_from(&mut wb, sheet)
        }
        _ => {
            let mut wb: calamine::Xlsx<_> =
                open_workbook(path).map_err(|e| AppError::DataFormat(format!("Excel 打开失败: {e:?}")))?;
            excel_rows_from(&mut wb, sheet)
        }
    }
}

/// 从已打开的工作簿读取目标 sheet 并转换为行集合。
fn excel_rows_from<RS, R>(wb: &mut R, sheet_name: Option<&str>) -> Result<Vec<Row>, AppError>
where
    R: Reader<RS>,
    RS: Read + Seek,
{
    let sheet = match sheet_name {
        Some(name) => {
            let exists = wb.sheet_names().iter().any(|s| s == name);
            if !exists {
                return Err(AppError::DataFormat(format!("Excel 工作表不存在: {name}")));
            }
            name.to_string()
        }
        None => wb
            .sheets_metadata()
            .iter()
            .find(|s| s.visible == SheetVisible::Visible)
            .map(|s| s.name.clone())
            .ok_or_else(|| AppError::DataFormat("Excel 文件中没有可见工作表".to_string()))?,
    };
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

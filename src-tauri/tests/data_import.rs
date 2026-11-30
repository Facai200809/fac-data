// tests/data_import.rs：导入管道集成测试（ADR-011 步骤 05）。
// 覆盖：表名归一化、csv/json 原生路径、xlsx（夹具经 zip 生成）/ 新建冲突 /
//       数据源更新（DROP + 重建）、drop + manifest 同步、并发导入串行化、异常路径。
// 链路跨 data/import + warehouse + fac（manifest），按 test-rule 归口 src-tauri/tests/。

mod common;

use fac_data_lib::data::{
    drop_table_and_register, ensure_skeleton, import_and_register, locate, normalize_table_name,
    read_manifest, update_datasource_and_register, ImportRequest, ImportSource,
};
use fac_data_lib::data::{Warehouse, IMPORT_MAX_BYTES};
use fac_data_lib::shared::error::AppError;

use common::test_workspace;

/// 构造导入请求（workspace 内文件 → 绝对路径；ImportSource 契约为绝对路径，
/// 相对路径归口由 agent 工具 / app command 先经 resolve 校验）
fn file_req(root: &std::path::Path, name: &str, sheet: Option<String>) -> ImportRequest {
    ImportRequest {
        source: file_source(root, name, sheet),
        name: None,
        alias: None,
    }
}

/// 构造文件导入源（重新导入/更新入口用；绝对路径，防穿越归口 app 层 resolve）
fn file_source(root: &std::path::Path, name: &str, sheet: Option<String>) -> ImportSource {
    ImportSource::FilePath {
        path: root.join(name),
        sheet,
    }
}

/// 表名归一化：小写、非法字符替换、数字开头加前缀、空名兜底
#[test]
fn test_normalize_table_name() {
    assert_eq!(normalize_table_name("Sales Report"), "sales_report");
    assert_eq!(normalize_table_name("2024-数据"), "t2024");
    assert_eq!(normalize_table_name("___"), "t");
    assert_eq!(normalize_table_name("My-Table!"), "my_table");
}

/// csv 新建导入：行数、列 schema（DuckDB 自动探测）与 manifest 登记一致
#[tokio::test]
async fn test_csv_import_registers_manifest() {
    let ws = test_workspace();
    let root = ws.path().to_path_buf();
    let layout = ensure_skeleton(&root).expect("skeleton");
    let warehouse = Warehouse::open(&layout).expect("warehouse");

    let report = import_and_register(&warehouse, &layout, file_req(&root, "sales.csv", None))
        .await
        .expect("导入成功");
    assert_eq!(report.table, "sales");
    assert_eq!(report.row_count, 4);

    let amount = report.columns.iter().find(|c| c.name == "amount").expect("amount 列");
    assert!(matches!(amount.ty, fac_data_lib::data::ColumnType::Float));
    let quantity = report.columns.iter().find(|c| c.name == "quantity").expect("quantity 列");
    assert!(matches!(quantity.ty, fac_data_lib::data::ColumnType::Integer));

    let manifest = read_manifest(&layout).expect("manifest");
    assert_eq!(manifest.tables.len(), 1, "manifest 登记 1 表");
    let entry = &manifest.tables[0];
    assert_eq!(entry.name, "sales");
    assert_eq!(entry.row_count, 4);
    assert!(matches!(&entry.origin, fac_data_lib::data::OriginRef::File { path, .. } if path == "sales.csv"));
    warehouse.shutdown().await.expect("shutdown");
}

/// json 导入：原生 read_json_auto 路径
#[tokio::test]
async fn test_json_import() {
    let ws = test_workspace();
    let root = ws.path().to_path_buf();
    let layout = ensure_skeleton(&root).expect("skeleton");
    let warehouse = Warehouse::open(&layout).expect("warehouse");

    let report = import_and_register(&warehouse, &layout, file_req(&root, "people.json", None))
        .await
        .expect("导入成功");
    assert_eq!(report.row_count, 3);
    let active = report.columns.iter().find(|c| c.name == "active").expect("active 列");
    assert!(matches!(active.ty, fac_data_lib::data::ColumnType::Boolean));
    warehouse.shutdown().await.expect("shutdown");
}

/// xlsx 导入（calamine 兜底路径；夹具经 zip 现场生成最小 xlsx）
#[tokio::test]
async fn test_xlsx_import() {
    let ws = test_workspace();
    let root = ws.path().to_path_buf();
    std::fs::write(root.join("goods.xlsx"), minimal_xlsx("data", &[&["item", "price"], &["x", "1.5"], &["y", "2"]]))
        .expect("write fixture");
    let layout = ensure_skeleton(&root).expect("skeleton");
    let warehouse = Warehouse::open(&layout).expect("warehouse");

    let report = import_and_register(&warehouse, &layout, file_req(&root, "goods.xlsx", None))
        .await
        .expect("导入成功");
    assert_eq!(report.row_count, 2);
    let price = report.columns.iter().find(|c| c.name == "price").expect("price 列");
    assert!(matches!(price.ty, fac_data_lib::data::ColumnType::Float));
    warehouse.shutdown().await.expect("shutdown");
}

/// 新建冲突：同名数据源已存在 → DataFormat（提示走更新入口）
#[tokio::test]
async fn test_create_conflicts_on_existing_table() {
    let ws = test_workspace();
    let root = ws.path().to_path_buf();
    let layout = ensure_skeleton(&root).expect("skeleton");
    let warehouse = Warehouse::open(&layout).expect("warehouse");

    import_and_register(&warehouse, &layout, file_req(&root, "sales.csv", None))
        .await
        .expect("首次导入");
    let err = import_and_register(&warehouse, &layout, file_req(&root, "sales.csv", None))
        .await
        .expect_err("同名新建应报错");
    assert!(matches!(err, AppError::DataFormat(_)), "实际: {err:?}");
    let manifest = read_manifest(&layout).expect("manifest");
    assert_eq!(manifest.tables[0].row_count, 4, "冲突报错不应改动已登记数据");
    warehouse.shutdown().await.expect("shutdown");
}

/// 更新数据源（重新导入）：换新文件 DROP + 重建 + 导入，登记 id/name/alias 保留、
/// 血缘 source 跟随新文件、表名沿用登记
#[tokio::test]
async fn test_update_datasource_rebuilds_table() {
    let ws = test_workspace();
    let root = ws.path().to_path_buf();
    std::fs::write(root.join("sales.csv"), "a,b\n1,x\n2,y\n").expect("write fixture");
    let layout = ensure_skeleton(&root).expect("skeleton");
    let warehouse = Warehouse::open(&layout).expect("warehouse");

    let report = import_and_register(
        &warehouse,
        &layout,
        ImportRequest {
            source: file_source(&root, "sales.csv", None),
            name: Some("销售数据".into()),
            alias: Some("2026 销售".into()),
        },
    )
    .await
    .expect("新建");
    let ds_id = report.datasource_id.clone();
    let first_updated = {
        let manifest = read_manifest(&layout).expect("manifest");
        manifest.datasources[0].updated_at
    };

    // 重新导入（换新文件）：行数与 updated_at 刷新，登记命名与表名不变
    std::fs::write(root.join("sales_v2.csv"), "a,b\n1,x\n2,y\n3,z\n4,w\n").expect("write v2 fixture");
    let updated =
        update_datasource_and_register(&warehouse, &layout, &ds_id, file_source(&root, "sales_v2.csv", None))
            .await
            .expect("更新");
    assert_eq!(updated.datasource_id, ds_id, "更新后 id 稳定");
    assert_eq!(updated.row_count, 4, "按新选文件重建");
    let manifest = read_manifest(&layout).expect("manifest");
    assert_eq!(manifest.tables[0].row_count, 4, "tables 条目同步刷新");
    assert_eq!(manifest.tables[0].name, "sales", "表名沿用登记，不随新文件名派生");
    assert_eq!(manifest.datasources.len(), 1, "不重复登记");
    assert_eq!(manifest.datasources[0].name, "销售数据", "用户命名保留");
    assert_eq!(manifest.datasources[0].alias.as_deref(), Some("2026 销售"));
    assert_eq!(manifest.datasources[0].source, "sales_v2.csv", "血缘 source 跟随新文件");
    assert!(manifest.datasources[0].updated_at > first_updated, "updated_at 刷新");

    // 更新不存在的登记 id → NotFound
    let err = update_datasource_and_register(&warehouse, &layout, "missing-id", file_source(&root, "sales_v2.csv", None))
        .await
        .expect_err("登记不存在");
    assert!(matches!(err, AppError::NotFound(_)));
    warehouse.shutdown().await.expect("shutdown");
}

/// drop：物理删表 + manifest 同步；重复删 → NotFound
#[tokio::test]
async fn test_drop_table_and_register() {
    let ws = test_workspace();
    let root = ws.path().to_path_buf();
    let layout = ensure_skeleton(&root).expect("skeleton");
    let warehouse = Warehouse::open(&layout).expect("warehouse");
    import_and_register(&warehouse, &layout, file_req(&root, "sales.csv", None))
        .await
        .expect("导入");

    drop_table_and_register(&warehouse, &layout, fac_data_lib::data::TableNamespace::Origin, "sales")
        .await
        .expect("删表");
    let manifest = read_manifest(&layout).expect("manifest");
    assert!(manifest.tables.is_empty(), "manifest 同步移除");
    assert!(manifest.datasources.is_empty(), "数据源登记同步移除");

    let err = drop_table_and_register(&warehouse, &layout, fac_data_lib::data::TableNamespace::Origin, "sales")
        .await
        .expect_err("二次删表应报 NotFound");
    assert!(matches!(err, AppError::NotFound(_)));
    warehouse.shutdown().await.expect("shutdown");
}

/// 数据源登记：导入落条目（id/name/alias/源路径/表名/更新时间），drop 同步移除；
/// 同表重导入 id 稳定且保留用户命名
#[tokio::test]
async fn test_datasource_registry_lifecycle() {
    let ws = test_workspace();
    let root = ws.path().to_path_buf();
    std::fs::write(root.join("sales.csv"), "a,b\n1,x\n2,y\n").expect("write fixture");
    let layout = ensure_skeleton(&root).expect("skeleton");
    let warehouse = Warehouse::open(&layout).expect("warehouse");

    // 首次导入：显式 name/alias
    let report = import_and_register(
        &warehouse,
        &layout,
        ImportRequest {
            source: ImportSource::FilePath { path: root.join("sales.csv"), sheet: None },
            name: Some("销售数据".into()),
            alias: Some("2026 销售".into()),
        },
    )
    .await
    .expect("导入");
    assert!(!report.datasource_id.is_empty(), "报告应回填登记 id");
    let manifest = read_manifest(&layout).expect("manifest");
    assert_eq!(manifest.datasources.len(), 1);
    let ds = &manifest.datasources[0];
    assert_eq!(ds.id, report.datasource_id);
    assert_eq!(ds.name, "销售数据");
    assert_eq!(ds.alias.as_deref(), Some("2026 销售"));
    assert_eq!(ds.source, "sales.csv");
    assert_eq!(ds.table, "sales");

    // 更新（不带命名）：id 稳定、保留用户命名
    let report2 = update_datasource_and_register(
        &warehouse,
        &layout,
        &report.datasource_id,
        file_source(&root, "sales.csv", None),
    )
    .await
    .expect("更新");
    assert_eq!(report2.datasource_id, report.datasource_id, "更新 id 稳定");
    let manifest = read_manifest(&layout).expect("manifest");
    assert_eq!(manifest.datasources.len(), 1, "不重复登记");
    assert_eq!(manifest.datasources[0].name, "销售数据");

    // 删表：登记同步移除
    drop_table_and_register(&warehouse, &layout, fac_data_lib::data::TableNamespace::Origin, "sales")
        .await
        .expect("删表");
    let manifest = read_manifest(&layout).expect("manifest");
    assert!(manifest.datasources.is_empty());
    warehouse.shutdown().await.expect("shutdown");
}

/// 异常路径：文件不存在 → NotFound；格式不支持 → DataFormat；超大文件 → DataFormat
#[tokio::test]
async fn test_import_rejects_invalid_sources() {
    let ws = test_workspace();
    let root = ws.path().to_path_buf();
    std::fs::write(root.join("bad.parquet"), "not supported").expect("write bad.parquet");
    let layout = ensure_skeleton(&root).expect("skeleton");
    let warehouse = Warehouse::open(&layout).expect("warehouse");

    let err = import_and_register(&warehouse, &layout, file_req(&root, "missing.csv", None))
        .await
        .expect_err("文件不存在");
    assert!(matches!(err, AppError::NotFound(_)));

    let err = import_and_register(&warehouse, &layout, file_req(&root, "bad.parquet", None))
        .await
        .expect_err("格式不支持");
    assert!(matches!(err, AppError::DataFormat(_)));
    warehouse.shutdown().await.expect("shutdown");
}

/// 超大文件拒绝（IMPORT_MAX_BYTES）：生成超过上限的虚拟文件过大（1 GiB），
/// 这里直接以 metadata 大小为触发点——用稀疏文件构造，落盘开销近似为 0
#[cfg(unix)]
#[tokio::test]
async fn test_import_rejects_oversized_file() {
    use std::io::Write;
    let ws = test_workspace();
    let root = ws.path().to_path_buf();
    let path = root.join("huge.csv");
    let f = std::fs::File::create(&path).expect("create");
    f.set_len(IMPORT_MAX_BYTES + 1).expect("sparse truncate");
    drop(f);
    let layout = ensure_skeleton(&root).expect("skeleton");
    let warehouse = Warehouse::open(&layout).expect("warehouse");
    let err = import_and_register(&warehouse, &layout, file_req(&root, "huge.csv", None))
        .await
        .expect_err("超上限应报错");
    assert!(matches!(err, AppError::DataFormat(_)));
    warehouse.shutdown().await.expect("shutdown");
}

/// 并发更新同一数据源：写 actor 串行执行，两次更新均成功且行数一致（"排队不拒绝"）
#[tokio::test]
async fn test_concurrent_updates_serialize() {
    let ws = test_workspace();
    let root = ws.path().to_path_buf();
    let layout = ensure_skeleton(&root).expect("skeleton");
    let warehouse = Warehouse::open(&layout).expect("warehouse");

    let report = import_and_register(&warehouse, &layout, file_req(&root, "sales.csv", None))
        .await
        .expect("首次导入");
    let ds_id = report.datasource_id;
    let (a, b) = tokio::join!(
        update_datasource_and_register(&warehouse, &layout, &ds_id, file_source(&root, "sales.csv", None)),
        update_datasource_and_register(&warehouse, &layout, &ds_id, file_source(&root, "sales.csv", None)),
    );
    assert!(a.is_ok(), "并发更新 A 成功: {:?}", a.err());
    assert!(b.is_ok(), "并发更新 B 成功: {:?}", b.err());
    let manifest = read_manifest(&layout).expect("manifest");
    assert_eq!(manifest.tables[0].row_count, 4, "串行重建后行数一致");
    warehouse.shutdown().await.expect("shutdown");
}

/// 外部文件导入：复制进 .fac/origin/ 留血缘副本
#[tokio::test]
async fn test_external_file_copied_into_origin() {
    let ws = test_workspace();
    let root = ws.path().to_path_buf();
    // 外部文件：tempdir 外的第二个目录
    let external = tempfile::TempDir::new().expect("external tempdir");
    std::fs::write(external.path().join("ext_sales.csv"), "a,b\n1,x\n").expect("write external");
    let layout = ensure_skeleton(&root).expect("skeleton");
    let warehouse = Warehouse::open(&layout).expect("warehouse");

    let report = import_and_register(
        &warehouse,
        &layout,
        ImportRequest {
            source: ImportSource::FilePath {
                path: external.path().join("ext_sales.csv"),
                sheet: None,
            },
            name: None,
            alias: None,
        },
    )
    .await
    .expect("导入成功");
    assert_eq!(report.row_count, 1);
    assert!(
        matches!(&report.origin, fac_data_lib::data::OriginRef::File { path, .. } if path.starts_with(".fac/origin/")),
        "外部文件血缘应指向 .fac/origin/ 副本"
    );
    assert!(layout.origin_dir.join("ext_sales.csv").is_file(), "副本已落盘");
    warehouse.shutdown().await.expect("shutdown");
}

// ── xlsx 最小夹具生成（calamine 只读，xlsx 无法手拼二进制；经 zip 组装 OOXML）──

/// 生成最小可解析 xlsx：单 sheet、inlineStr 表头 + 混合数据行
fn minimal_xlsx(sheet_name: &str, rows: &[&[&str]]) -> Vec<u8> {
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    let mut sheet_rows = String::new();
    for (row_idx, cells) in rows.iter().enumerate() {
        let row_no = row_idx + 1;
        let mut row_xml = format!(r#"<row r="{row_no}">"#);
        for (col_idx, value) in cells.iter().enumerate() {
            let col_letter = char::from(b'A' + col_idx as u8);
            let cell_ref = format!("{col_letter}{row_no}");
            if row_idx == 0 {
                // 首行 = 表头（inlineStr）
                row_xml.push_str(&format!(
                    r#"<c r="{cell_ref}" t="inlineStr"><is><t>{value}</t></is></c>"#
                ));
            } else if let Ok(number) = value.parse::<f64>() {
                row_xml.push_str(&format!(r#"<c r="{cell_ref}"><v>{number}</v></c>"#));
            } else {
                row_xml.push_str(&format!(
                    r#"<c r="{cell_ref}" t="inlineStr"><is><t>{value}</t></is></c>"#
                ));
            }
        }
        row_xml.push_str("</row>");
        sheet_rows.push_str(&row_xml);
    }
    let sheet_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{sheet_rows}</sheetData></worksheet>"#
    );
    let workbook_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="{sheet_name}" sheetId="1" r:id="rId1"/></sheets></workbook>"#
    );
    let content_types = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
</Types>"#;
    let root_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#;
    let workbook_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#;

    let buf = std::io::Cursor::new(Vec::new());
    let mut zip = ZipWriter::new(buf);
    let options = SimpleFileOptions::default();
    for (name, content) in [
        ("[Content_Types].xml", content_types),
        ("_rels/.rels", root_rels),
        ("xl/workbook.xml", &workbook_xml),
        ("xl/_rels/workbook.xml.rels", workbook_rels),
        ("xl/worksheets/sheet1.xml", &sheet_xml),
    ] {
        zip.start_file(name, options).expect("zip entry");
        zip.write_all(content.as_bytes()).expect("zip write");
    }
    zip.finish().expect("zip finish").into_inner()
}

/// locate 前置依赖：未建骨架时导入路径报错（locate NotFound）
#[tokio::test]
async fn test_import_requires_skeleton() {
    let ws = test_workspace();
    let root = ws.path().to_path_buf();
    let err = locate(&root).expect_err("未建骨架");
    assert!(matches!(err, AppError::NotFound(_)));
}

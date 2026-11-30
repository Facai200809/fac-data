// tests/data_warehouse.rs：DuckDB 网关集成测试（ADR-011 步骤 04）。
// 覆盖：三 schema 初始化、读网关语句白名单、LIMIT 注入与 truncated、
//       并发读写互不阻塞、reconcile 对账（移除/校正/补登）、打开失败错误语义。
// 链路跨 data/warehouse + fac（manifest），按 test-rule 归口 src-tauri/tests/。

mod common;

use fac_data_lib::data::fac::TableNamespace;
use fac_data_lib::data::{
    ensure_skeleton, import_and_register, read_manifest, write_manifest, ImportRequest,
    ImportSource, READ_QUERY_MAX_ROWS,
};
use fac_data_lib::data::Warehouse;
use fac_data_lib::shared::error::AppError;

use common::test_workspace;

/// 打开 warehouse 并导入 sales.csv（返回句柄供断言）
async fn open_with_sales() -> (common::TestWorkspace, std::sync::Arc<Warehouse>) {
    let ws = test_workspace();
    let layout = ensure_skeleton(ws.path()).expect("skeleton");
    let warehouse = Warehouse::open(&layout).expect("warehouse");
    import_and_register(
        &warehouse,
        &layout,
        ImportRequest {
            // ImportSource 契约为绝对路径（相对路径在入口层先 resolve）
            source: ImportSource::FilePath { path: ws.path().join("sales.csv"), sheet: None },
            name: None,
            alias: None,
        },
    )
    .await
    .expect("导入 sales");
    (ws, warehouse)
}

/// 打开即建三 schema：origin/derived/metrics 均出现在 information_schema
#[tokio::test]
async fn test_open_creates_three_schemas() {
    let (_ws, warehouse) = open_with_sales().await;
    let result = warehouse
        .read_query("SELECT schema_name FROM information_schema.schemata")
        .await
        .expect("查询 schemata");
    let names: Vec<&str> = result
        .rows
        .iter()
        .filter_map(|r| r.get("schema_name").and_then(|v| v.as_str()))
        .collect();
    for schema in ["origin", "derived", "metrics"] {
        assert!(names.contains(&schema), "应包含 schema {schema}，实际 {names:?}");
    }
    warehouse.shutdown().await.expect("shutdown");
}

/// 读网关语句白名单：写语义语句（DELETE/UPDATE/INSERT/DROP/CREATE TABLE）→ InvalidArgs
#[tokio::test]
async fn test_read_query_rejects_write_statements() {
    let (_ws, warehouse) = open_with_sales().await;
    for sql in [
        "DELETE FROM origin.sales",
        "UPDATE origin.sales SET amount = 0",
        "INSERT INTO origin.sales VALUES (1)",
        "DROP TABLE origin.sales",
        "CREATE TABLE origin.x (a INTEGER)",
        "TRUNCATE TABLE origin.sales",
    ] {
        let err = warehouse.read_query(sql).await.expect_err(sql);
        assert!(matches!(err, AppError::InvalidArgs(_)), "{sql} 应拒绝");
    }
    warehouse.shutdown().await.expect("shutdown");
}

/// LIMIT 注入：超上限查询自动截断（10 000 行），total_matched 反映截断前总数
#[tokio::test]
async fn test_read_query_limit_injection_and_truncated() {
    let (_ws, warehouse) = open_with_sales().await;
    let result = warehouse
        .read_query("SELECT * FROM range(50000)")
        .await
        .expect("查询");
    assert_eq!(result.rows.len(), READ_QUERY_MAX_ROWS, "截断到上限");
    assert_eq!(result.total_matched, 50000);
    assert!(result.truncated);
    warehouse.shutdown().await.expect("shutdown");
}

/// 未超上限：不截断；空结果 total_matched = 0
#[tokio::test]
async fn test_read_query_no_truncation_under_limit() {
    let (_ws, warehouse) = open_with_sales().await;
    let result = warehouse.read_query("SELECT * FROM origin.sales").await.expect("查询");
    assert_eq!(result.rows.len(), 4);
    assert_eq!(result.total_matched, 4);
    assert!(!result.truncated);

    let empty = warehouse.read_query("SELECT * FROM origin.sales WHERE amount < 0").await.expect("查询");
    assert!(empty.rows.is_empty());
    assert_eq!(empty.total_matched, 0);
    assert!(!empty.truncated);
    warehouse.shutdown().await.expect("shutdown");
}

/// 结尾分号剥离：`SELECT ...;` 不破坏 LIMIT 包裹与 count 统计
#[tokio::test]
async fn test_read_query_strips_trailing_semicolon() {
    let (_ws, warehouse) = open_with_sales().await;
    let result = warehouse
        .read_query("SELECT * FROM origin.sales WHERE amount > 100;")
        .await
        .expect("带分号查询应正常执行");
    assert_eq!(result.total_matched, 2);
    assert!(!result.truncated);
    warehouse.shutdown().await.expect("shutdown");
}

/// 元数据语句白名单内可执行：DESCRIBE（不可包裹，total = 返回行数）
#[tokio::test]
async fn test_read_query_describe_statement() {    let (_ws, warehouse) = open_with_sales().await;
    let result = warehouse.read_query("DESCRIBE origin.sales").await.expect("DESCRIBE");
    let names: Vec<&str> = result
        .rows
        .iter()
        .filter_map(|r| r.get("column_name").and_then(|v| v.as_str()))
        .collect();
    assert!(names.contains(&"product"), "DESCRIBE 应列出 product 列");
    assert!(!result.truncated);
    warehouse.shutdown().await.expect("shutdown");
}

/// 并发读写互不阻塞：读查询与导入作业同时进行（读连接独立，不受写 actor 占用影响）
#[tokio::test]
async fn test_read_write_concurrency() {
    let (ws, warehouse) = open_with_sales().await;
    let read = warehouse.read_query("SELECT count(*) AS n FROM origin.sales");
    let layout = ensure_skeleton(ws.path()).expect("skeleton");
    let write = import_and_register(
        &warehouse,
        &layout,
        ImportRequest {
            source: ImportSource::FilePath { path: ws.path().join("people.json"), sheet: None },
            name: None,
            alias: None,
        },
    );
    let (r, w) = tokio::join!(read, write);
    r.expect("读不阻塞");
    w.expect("写排队完成");
    warehouse.shutdown().await.expect("shutdown");
}

/// reconcile：manifest 虚假行数 → 以 db 为准校正；manifest 多余条目 → 移除
#[tokio::test]
async fn test_reconcile_corrects_and_removes() {
    let (ws, warehouse) = open_with_sales().await;
    let layout = ensure_skeleton(ws.path()).expect("skeleton");
    let mut manifest = read_manifest(&layout).expect("manifest");
    // 虚假行数 + 幽灵表
    manifest.tables[0].row_count = 999;
    manifest.tables.push(fac_data_lib::data::TableEntry {
        name: "ghost".into(),
        namespace: TableNamespace::Origin,
        columns: vec![],
        row_count: 1,
        origin: fac_data_lib::data::OriginRef::Derived { from: vec![] },
        imported_at: chrono::Utc::now(),
    });
    write_manifest(&layout, &manifest).expect("write manifest");

    let corrected = warehouse.reconcile(&read_manifest(&layout).expect("manifest")).await.expect("reconcile");
    assert_eq!(corrected.tables.len(), 1, "幽灵表被移除");
    assert_eq!(corrected.tables[0].name, "sales");
    assert_eq!(corrected.tables[0].row_count, 4, "行数以 db 为准");
    warehouse.shutdown().await.expect("shutdown");
}

/// reconcile：db 有表 manifest 未登记 → 补登
#[tokio::test]
async fn test_reconcile_registers_untracked_table() {
    let (ws, warehouse) = open_with_sales().await;
    let layout = ensure_skeleton(ws.path()).expect("skeleton");
    // 从 manifest 中移除 sales（制造"db 有 manifest 无"）
    let mut manifest = read_manifest(&layout).expect("manifest");
    manifest.tables.clear();
    write_manifest(&layout, &manifest).expect("write manifest");

    let corrected = warehouse
        .reconcile(&read_manifest(&layout).expect("manifest"))
        .await
        .expect("reconcile");
    assert_eq!(corrected.tables.len(), 1, "db 存在表补登");
    assert_eq!(corrected.tables[0].name, "sales");
    assert_eq!(corrected.tables[0].row_count, 4);
    assert!(matches!(&corrected.tables[0].origin, fac_data_lib::data::OriginRef::Derived { from } if from.is_empty()),
        "补登血缘未知，登记为空来源派生");
    warehouse.shutdown().await.expect("shutdown");
}

/// 打开失败错误语义：db 文件损坏（非 DuckDB 格式）→ InvalidPath 携带原错误
#[tokio::test]
async fn test_open_invalid_db_file_maps_to_invalid_path() {
    let ws = test_workspace();
    let layout = ensure_skeleton(ws.path()).expect("skeleton");
    std::fs::write(&layout.db, "this is not a duckdb file").expect("写坏 db 文件");
    let err = Warehouse::open(&layout).err().expect("损坏文件应报错");
    assert!(matches!(err, AppError::InvalidPath(_)));
    assert!(err.to_string().contains("打开失败"), "错误应携带语义文案");
}

/// shutdown 幂等安全：重复关闭不 panic，关闭后读写报错上抛
#[tokio::test]
async fn test_shutdown_terminates_actor() {
    let (ws, warehouse) = open_with_sales().await;
    warehouse.shutdown().await.expect("首次 shutdown");
    // actor 已停止：写作业受理失败（通道关闭）
    let layout = ensure_skeleton(ws.path()).expect("skeleton");
    let result = import_and_register(
        &warehouse,
        &layout,
        ImportRequest {
            source: ImportSource::FilePath { path: ws.path().join("sales.csv"), sheet: None },
            name: None,
            alias: None,
        },
    )
    .await;
    assert!(result.is_err(), "actor 停止后写作业应报错");
    // 二次 shutdown 不 panic
    warehouse.shutdown().await.expect("二次 shutdown");
}

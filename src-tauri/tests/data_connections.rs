// tests/data_connections.rs：加密凭证注册表集成测试（ADR-011 步骤 06）。
// 覆盖：add/list/remove 全链路 + manifest 同步、密文不落明文、
//       盐不匹配 → broken（不整体失败）、sqlite 无凭证形态。
// 链路跨 data/connections + fac（manifest），按 test-rule 归口 src-tauri/tests/。

mod common;

use fac_data_lib::data::{
    ensure_skeleton, read_manifest, ConnectionRegistry, NewConnection, CONNECTIONS_FILE,
};
use fac_data_lib::shared::error::AppError;

use common::test_workspace;

/// 测试盐（store 侧 get_or_create_salt 的等价输入）
const SALT: &str = "test-salt-1234567890";

/// 新建连接入参
fn new_conn(kind: &str, secret: Option<&str>) -> NewConnection {
    NewConnection {
        kind: kind.to_string(),
        host: "db.example.com".into(),
        port: 5432,
        database: "analytics".into(),
        user: "analyst".into(),
        secret: secret.map(|s| s.to_string()),
    }
}

/// add → list → remove 全链路：manifest 登记、密文落盘不含明文、删除同步
#[tokio::test]
async fn test_add_list_remove_roundtrip() {
    let ws = test_workspace();
    let layout = ensure_skeleton(ws.path()).expect("skeleton");
    let registry = ConnectionRegistry::load(&layout, SALT).expect("load");

    let summary = registry
        .add(&layout, &mut read_manifest(&layout).expect("manifest"), new_conn("postgres", Some("hunter2secret")))
        .await
        .expect("add");
    assert_eq!(summary.secret_state, "ok");

    // 密文文件存在且不含明文（全链路日志/落盘红线）
    let file = layout.origin_dir.join(CONNECTIONS_FILE);
    assert!(file.is_file(), "connections.json 落盘");
    let raw = std::fs::read_to_string(&file).expect("read");
    assert!(!raw.contains("hunter2secret"), "connections.json 不允许出现明文密码");

    // manifest 登记同步
    let manifest = read_manifest(&layout).expect("manifest");
    assert_eq!(manifest.connections.len(), 1);
    assert_eq!(manifest.connections[0].id, summary.id);

    // 内存列表（脱敏形态）
    let list = registry.list().await;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].user, "analyst");

    // 重开注册表（同盐）→ 解密成功
    let reloaded = ConnectionRegistry::load(&layout, SALT).expect("reload");
    let list = reloaded.list().await;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].secret_state, "ok");

    // 删除：文件 + manifest + 缓存同步
    reloaded
        .remove(&layout, &mut read_manifest(&layout).expect("manifest"), &summary.id)
        .await
        .expect("remove");
    assert!(reloaded.list().await.is_empty());
    let manifest = read_manifest(&layout).expect("manifest");
    assert!(manifest.connections.is_empty());
}

/// 盐不匹配（换盐后重载）→ 该条目 broken（不整体失败，列表仍可读）
#[tokio::test]
async fn test_wrong_salt_marks_broken() {
    let ws = test_workspace();
    let layout = ensure_skeleton(ws.path()).expect("skeleton");
    let registry = ConnectionRegistry::load(&layout, SALT).expect("load");
    registry
        .add(&layout, &mut read_manifest(&layout).expect("manifest"), new_conn("mysql", Some("s3cret-pass")))
        .await
        .expect("add");

    let reloaded = ConnectionRegistry::load(&layout, "another-salt").expect("换盐加载不整体失败");
    let list = reloaded.list().await;
    assert_eq!(list.len(), 1, "损坏条目保留在列表");
    assert_eq!(list[0].secret_state, "broken", "盐不匹配 → broken");
}

/// sqlite 无凭证形态：secret None → 密文字段为 null，状态 ok
#[tokio::test]
async fn test_sqlite_no_secret() {
    let ws = test_workspace();
    let layout = ensure_skeleton(ws.path()).expect("skeleton");
    let registry = ConnectionRegistry::load(&layout, SALT).expect("load");
    let summary = registry
        .add(&layout, &mut read_manifest(&layout).expect("manifest"), new_conn("sqlite", None))
        .await
        .expect("add");
    assert_eq!(summary.secret_state, "ok");

    let reloaded = ConnectionRegistry::load(&layout, SALT).expect("reload");
    let list = reloaded.list().await;
    assert_eq!(list[0].secret_state, "ok", "无凭证条目不因解密失败置 broken");

    // 密文字段为 null（无凭证形态，不产生密文）
    let raw = std::fs::read_to_string(layout.origin_dir.join(CONNECTIONS_FILE)).expect("read");
    assert!(raw.contains("\"encryptedSecret\": null"), "无凭证记录密文字段为 null");
}

/// 删除不存在的连接 → NotFound
#[tokio::test]
async fn test_remove_missing_connection() {
    let ws = test_workspace();
    let layout = ensure_skeleton(ws.path()).expect("skeleton");
    let registry = ConnectionRegistry::load(&layout, SALT).expect("load");
    let err = registry
        .remove(&layout, &mut read_manifest(&layout).expect("manifest"), "no-such-id")
        .await
        .expect_err("删除不存在连接");
    assert!(matches!(err, AppError::NotFound(_)));
}

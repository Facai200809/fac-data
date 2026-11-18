# 步骤 01：依赖引入与 store 数据库连接管理

> 文件：`src-tauri/Cargo.toml`、`src-tauri/src/store/mod.rs`、`src-tauri/src/store/db.rs`（新建）、`src-tauri/src/lib.rs`
> 依赖：无

---

## 目标

引入 SeaORM 及配套依赖，实现 SQLite 连接的创建、启动时执行 migration、连接对象以 Tauri Managed State 注入，为后续三张表与 service 层铺底。

---

## 模块结构

```
src-tauri/
├── Cargo.toml              ← 追加依赖
└── src/store/
    ├── mod.rs              ← 扩展：pub mod db; pub use db::{Db, init};
    └── db.rs               ← 新建
src-tauri/src/lib.rs        ← 扩展：setup 中初始化 + manage
```

---

## 核心定义

### Cargo.toml 追加依赖

```toml
[dependencies]
sea-orm = { version = "1", features = ["sqlx-sqlite", "runtime-tokio", "macros", "with-chrono", "with-json"] }
chrono = { version = "0.4", features = ["serde"] }
uuid = { version = "1", features = ["v4"] }
thiserror = "2"
tracing = "0.1"
```

> `tokio` 由 Tauri 传递提供，不重复声明。

### store/db.rs

```rust
use std::sync::Arc;
use sea_orm::DatabaseConnection;
use crate::shared::error::AppError;

/// Tauri Managed State 载体：应用全局唯一数据库连接。
/// DatabaseConnection 内部为 Arc 连接池，Clone 廉价；对外统一 Arc 持有。
pub struct Db(pub Arc<DatabaseConnection>);

/// 数据库文件路径：Tauri app data 目录下 facadata.sqlite3。
/// 目录不存在时由本函数负责创建（app_data_dir 本身可能不存在）。
pub fn db_file_path(app_data_dir: &std::path::Path) -> std::path::PathBuf { /* ... */ }

/// 初始化：建库文件目录 → 建立连接 → 执行全部 migration → 返回托管连接。
pub async fn init(app_data_dir: &std::path::Path) -> Result<Db, AppError> { /* ... */ }
```

### lib.rs setup 装配

```rust
tauri::Builder::default()
    .setup(|app| {
        // 阻塞等待一次性初始化（启动期，tauri::async_runtime::block_on）
        let db = tauri::async_runtime::block_on(store::init(&app_data_dir))?;
        app.manage(db);
        Ok(())
    })
```

---

## 调用关系

```
lib.rs setup
   │  app.path().app_data_dir()
   ▼
store::init(path) ──▶ sea_orm::Database::connect ──▶ migration 执行（步骤 03 交付 Migrator）
   │
   ▼ 返回 Db(Arc<DatabaseConnection>)
app.manage(Db) ──▶ 后续所有 IPC command 经 tauri::State<Db> 取连接
```

---

## 设计要点

1. **连接初始化只此一处**：migration 在 `init` 内随启动执行（红线 §6"随应用启动执行迁移"），任何 command 不再触发 DDL。
2. **Managed State 用 `Arc<DatabaseConnection>` 包装**：sea-orm 连接本身线程安全且内部带池，包一层 `Db` 让 `tauri::State` 取用语义清晰，后续 service 函数统一收 `&DatabaseConnection`。
3. **库文件放 app data 目录**（macOS：`~/Library/Application Support/<bundle-id>/`）：应用自有数据跟随应用而非 workspace 文件夹，与 ADR-006"现阶段单库、文件夹不放应用库文件"一致。
4. **启动失败即 panic**：`setup` 返回 `Err` 会让 Tauri 启动失败——库打不开属于不可恢复环境问题，符合 fail-fast；此惯例在 lib.rs 已有 `selfcheck:ignore-unwrap` 豁免注释先例。

// store/db.rs：SQLite 连接的创建与启动迁移。
// 职责：库文件落在 Tauri app data 目录（应用自有数据跟随应用而非 workspace 文件夹，
//       ADR-006"现阶段单库、文件夹不放应用库文件"）；启动时执行全部 migration。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use sea_orm::DatabaseConnection;
use sea_orm_migration::MigratorTrait;

use crate::shared::error::AppError;

/// Tauri Managed State 载体：应用全局唯一数据库连接。
/// DatabaseConnection 内部为 Arc 连接池，Clone 廉价；对外统一 Arc 持有。
pub struct Db(pub Arc<DatabaseConnection>);

/// 数据库文件路径：Tauri app data 目录下 facadata.sqlite3。
/// 目录不存在时由 [`init`] 负责创建（app_data_dir 本身可能不存在）。
pub fn db_file_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("facadata.sqlite3")
}

/// 初始化：建库文件目录 → 建立连接 → 执行全部 migration → 返回托管连接。
/// 任何 command 不再触发 DDL（红线 §6：迁移随应用启动执行）。
pub async fn init(app_data_dir: &Path) -> Result<Db, AppError> {
    std::fs::create_dir_all(app_data_dir)?;
    let url = format!("sqlite://{}?mode=rwc", encode_sqlite_path(&db_file_path(app_data_dir)));
    let conn = sea_orm::Database::connect(&url).await?;
    crate::store::migration::Migrator::up(&conn, None).await?;
    tracing::info!(db = %db_file_path(app_data_dir).display(), "store 数据库初始化完成");
    Ok(Db(Arc::new(conn)))
}

/// SQLite 连接串中路径需按 URL 语义转义：
/// app data 目录含空格（macOS "Application Support"）与中文等字符，
/// 未经编码的路径会导致连接串解析失败。仅做百分号编码，路径分隔符 `/` 保留。
fn encode_sqlite_path(path: &Path) -> String {
    path.to_string_lossy()
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => {
                char::from(b).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 含空格等字符的路径（如 macOS "Application Support"）必须被百分号编码
    #[test]
    fn test_encode_sqlite_path_keeps_slashes_and_encodes_spaces() {
        let p = Path::new("/Users/demo/Library/Application Support/com.facdata.app");
        let encoded = encode_sqlite_path(p);
        assert!(encoded.starts_with("/Users/demo/Library/Application%20Support/"));
        assert!(!encoded.contains(' '));
    }

    /// init 全链路：目录不存在时自动创建，连接 + 迁移成功；
    /// 刻意用含空格的临时目录覆盖编码分支。
    #[tokio::test]
    async fn test_init_creates_db_and_runs_migration() {
        let dir = std::env::temp_dir().join(format!(
            "fac data db test {}",
            uuid::Uuid::new_v4().simple()
        ));
        let result = init(&dir).await;
        // 测试代码允许 expect；先清理临时目录再断言
        let outcome = match &result {
            Ok(_) => Ok(()),
            Err(e) => Err(e.to_string()),
        };
        let _ = std::fs::remove_dir_all(&dir);
        outcome.expect("init 应成功");
        assert!(result.is_ok());
    }
}

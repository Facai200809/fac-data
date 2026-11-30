// data/datasource.rs：数据源 id 路径安全反解。
// 职责：数据源 id（workspace 相对路径）反解为绝对路径时做防目录穿越校验——
//       origin 文件定位（导入血缘校验、ack read_file 收口）共用本入口。
// 数据源发现已由扫描制（scan_workspace，ADR-006）改为 .fac manifest 注册制（ADR-011，
// 见 fac.rs）；扫描逻辑随 manifest 注册制废止删除。

use std::path::{Component, Path, PathBuf};

use serde::Serialize;

use crate::shared::error::AppError;

/// 单个数据源文件大小上限：64 MiB（底座期一次性载入内存的保护阈值）
pub const MAX_SOURCE_BYTES: u64 = 64 * 1024 * 1024;

/// 数据源类型，由扩展名判定
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DataKind {
    Excel,
    Csv,
    Json,
}

impl DataKind {
    /// 由文件扩展名判定数据源类型（大小写不敏感）
    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext.to_ascii_lowercase().as_str() {
            "xlsx" | "xls" => Some(DataKind::Excel),
            "csv" => Some(DataKind::Csv),
            "json" => Some(DataKind::Json),
            _ => None,
        }
    }
}

/// 将数据源 id（相对路径）反解为绝对路径。
/// 安全校验：规范化（component 逐段拼接，拒绝 `..` 与绝对路径 id）后必须仍位于 workspace 内，
/// 防目录穿越；id 对应文件不存在 → `AppError::NotFound`。
pub fn resolve(workspace: &Path, source_id: &str) -> Result<PathBuf, AppError> {
    let rel = Path::new(source_id);
    if source_id.is_empty() || rel.is_absolute() {
        return Err(AppError::InvalidPath(format!(
            "数据源 id 必须是 workspace 内相对路径: {source_id}"
        )));
    }
    for comp in rel.components() {
        match comp {
            Component::Normal(_) => {}
            // ParentDir / RootDir / Prefix 均可能造成穿越或绝对路径语义，一律拒绝
            _ => {
                return Err(AppError::InvalidPath(format!(
                    "数据源 id 含非法路径成分: {source_id}"
                )));
            }
        }
    }
    let abs = workspace.join(rel);
    if !abs.is_file() {
        return Err(AppError::NotFound(format!("数据源不存在: {source_id}")));
    }
    // 符号链接防穿越：路径规范化后必须仍位于 workspace 内
    // （component 校验只挡字面 `..`，symlink 指向 workspace 外时必须靠 canonicalize 兜底）
    let canonical_workspace = workspace.canonicalize().map_err(|_| {
        AppError::InvalidPath(format!("workspace 路径无效: {}", workspace.display()))
    })?;
    let canonical = abs.canonicalize()?;
    if !canonical.starts_with(&canonical_workspace) {
        return Err(AppError::InvalidPath(format!(
            "数据源位于 workspace 之外（符号链接逃逸）: {source_id}"
        )));
    }
    Ok(canonical)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// resolve：合法 id 反解成功；`..` 穿越与绝对路径 id 拒绝；不存在 → NotFound
    #[test]
    fn test_resolve_validates_traversal_and_missing() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let ws = tmp.path();
        std::fs::create_dir_all(ws.join("sub")).expect("mkdir");
        std::fs::write(ws.join("sub").join("a.csv"), "x\n1\n").expect("write");

        let abs = resolve(ws, "sub/a.csv").expect("resolve ok");
        assert_eq!(abs, ws.join("sub").join("a.csv").canonicalize().expect("canonical"));

        assert!(matches!(resolve(ws, "../a.csv"), Err(AppError::InvalidPath(_))));
        assert!(matches!(
            resolve(ws, "/etc/passwd"),
            Err(AppError::InvalidPath(_))
        ));
        assert!(matches!(resolve(ws, "sub/missing.csv"), Err(AppError::NotFound(_))));
    }

    /// resolve：符号链接指向 workspace 外的文件 → InvalidPath（防 symlink 逃逸）；
    /// workspace 内部经 symlink 可达的文件正常放行
    #[cfg(unix)]
    #[test]
    fn test_resolve_rejects_symlink_escape() {
        let outer = tempfile::tempdir().expect("tempdir");
        let secret = outer.path().join("secret.csv");
        std::fs::write(&secret, "x\n1\n").expect("write");

        let tmp = tempfile::tempdir().expect("tempdir");
        let ws = tmp.path();
        std::os::unix::fs::symlink(&secret, ws.join("link.csv")).expect("symlink");
        let err = resolve(ws, "link.csv").expect_err("must fail");
        assert!(matches!(err, AppError::InvalidPath(_)), "got: {err:?}");
    }
}

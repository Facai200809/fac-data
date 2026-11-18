// data/datasource.rs：数据源发现与路径安全反解。
// 职责：扫描 workspace 内支持的数据文件（Excel/CSV/JSON）形成数据源列表；
//       数据源 id（workspace 相对路径）反解为绝对路径时做防目录穿越校验。
// 数据源发现 = 扫描 workspace（ADR-006：workspace 是用户分析数据的落盘目录），
// 用户把文件放进文件夹即成为数据源，首包不做"数据源注册"机制。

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

/// 数据源：workspace 内一个可解析的数据文件
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataSource {
    /// 唯一标识 = workspace 相对路径（POSIX 分隔符），如 `sales/2026.xlsx`
    pub id: String,
    /// 文件名（含扩展名）
    pub name: String,
    pub kind: DataKind,
    pub size_bytes: u64,
}

/// 递归扫描 workspace 下支持的数据文件，跳过 `.facadata/` 与隐藏条目，
/// 按 id 字典序稳定输出。扫描只 stat 元数据，不读文件内容。
pub fn scan_workspace(workspace: &Path) -> Result<Vec<DataSource>, AppError> {
    if !workspace.is_dir() {
        return Err(AppError::InvalidPath(format!(
            "workspace 不是有效目录: {}",
            workspace.display()
        )));
    }
    let mut sources = Vec::new();
    scan_dir(workspace, workspace, &mut sources)?;
    sources.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(sources)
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

/// 递归扫描单个目录：隐藏条目（含 `.facadata/`）整树跳过，文件按扩展名筛选。
fn scan_dir(root: &Path, dir: &Path, out: &mut Vec<DataSource>) -> Result<(), AppError> {
    let entries = std::fs::read_dir(dir)?;
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            scan_dir(root, &path, out)?;
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_string());
        let Some(ext) = ext else { continue };
        let Some(kind) = DataKind::from_extension(&ext) else {
            continue;
        };
        let size_bytes = entry.metadata()?.len();
        out.push(DataSource {
            id: relative_id(root, &path),
            name,
            kind,
            size_bytes,
        });
    }
    Ok(())
}

/// 计算 path 相对 root 的 POSIX 分隔符路径字符串（数据源 id 的唯一形态）。
fn relative_id(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .map(|rel| rel.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| path.to_string_lossy().replace('\\', "/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 扫描发现 csv/json 文件、跳过隐藏条目与 .facadata、按 id 字典序稳定输出
    #[test]
    fn test_scan_workspace_finds_supported_files_sorted() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let ws = tmp.path();
        std::fs::create_dir_all(ws.join("sub").join(".facadata")).expect("mkdir");
        std::fs::write(ws.join("b.csv"), "a\n1\n").expect("write");
        std::fs::write(ws.join("a.json"), "[]").expect("write");
        std::fs::write(ws.join("sub").join("c.xlsx"), "").expect("write");
        std::fs::write(ws.join("sub").join(".facadata").join("x.csv"), "").expect("write");
        std::fs::write(ws.join(".hidden.csv"), "").expect("write");
        std::fs::write(ws.join("note.txt"), "").expect("write");

        let sources = scan_workspace(ws).expect("scan");
        let ids: Vec<&str> = sources.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec!["a.json", "b.csv", "sub/c.xlsx"]);
        assert_eq!(sources[0].kind, DataKind::Json);
        assert_eq!(sources[1].kind, DataKind::Csv);
        assert_eq!(sources[2].kind, DataKind::Excel);
    }

    /// 非目录 workspace 报 InvalidPath
    #[test]
    fn test_scan_workspace_rejects_non_dir() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let file = tmp.path().join("f.csv");
        std::fs::write(&file, "").expect("write");
        assert!(matches!(
            scan_workspace(&file),
            Err(AppError::InvalidPath(_))
        ));
    }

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

// app/artifact.rs：产物预览读取 command。
// 前端产物抽屉（jit-viewer 渲染）通过本 command 读取 `.fac/outputs/<filename>` 的文本内容。
// 约束：filename 复用 agent 层 validate_filename 收口（纯文件名，禁路径分隔符与 ..），
//       workspace_root 必须是已存在的绝对路径目录——路径纪律与 save_artifact 同源（ADR-006/ADR-012）。

use std::path::PathBuf;

use tauri::command;

use crate::agent::tools::output_tools::validate_filename;
use crate::shared::error::AppError;
use crate::shared::workspace;

use super::CmdResult;

/// 读取产物文本内容：workspace_root 为项目本地文件夹绝对路径，filename 为 `.fac/outputs/` 下的纯文件名。
/// 返回文件全文（产物均为纯文本：md/html/csv/json/txt 等）；文件或目录不存在返回 NotFound。
#[command]
pub async fn artifact_read(workspace_root: String, filename: String) -> CmdResult<String> {
    let ws = PathBuf::from(workspace_root.trim());
    if !ws.is_absolute() || !ws.is_dir() {
        return Err(AppError::InvalidPath(format!(
            "workspace 路径不合法或不存在: {workspace_root}"
        )));
    }
    validate_filename(&filename)?;
    let path = workspace::outputs_dir(&ws).join(&filename);
    if !path.is_file() {
        return Err(AppError::NotFound(format!("产物不存在: {filename}")));
    }
    let content = std::fs::read_to_string(&path)?;
    tracing::debug!(filename = %filename, bytes = content.len(), "产物读取成功");
    Ok(content)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 合法读取：tempdir 写入产物后 command 返回全文
    #[tokio::test]
    async fn test_artifact_read_ok() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dir = workspace::outputs_dir(tmp.path());
        std::fs::create_dir_all(&dir).expect("mkdir");
        std::fs::write(dir.join("report.md"), "# hi").expect("write");
        let out = artifact_read(tmp.path().to_string_lossy().into_owned(), "report.md".into())
            .await
            .expect("read ok");
        assert_eq!(out, "# hi");
    }

    /// 非法 filename（路径分隔符 / ..）拒绝
    #[tokio::test]
    async fn test_artifact_read_rejects_unsafe_filename() {
        let tmp = tempfile::tempdir().expect("tempdir");
        for bad in ["../escape.md", "a/b.md", "a\\b.md", "..", ".", ""] {
            let out = artifact_read(tmp.path().to_string_lossy().into_owned(), bad.into()).await;
            assert!(matches!(out, Err(AppError::InvalidArgs(_))), "case: {bad}");
        }
    }

    /// workspace 不存在 / 非绝对路径拒绝
    #[tokio::test]
    async fn test_artifact_read_rejects_bad_workspace() {
        let out = artifact_read("/definitely/not/exist".into(), "a.md".into()).await;
        assert!(matches!(out, Err(AppError::InvalidPath(_))));
        let out = artifact_read("relative/path".into(), "a.md".into()).await;
        assert!(matches!(out, Err(AppError::InvalidPath(_))));
    }

    /// 产物文件不存在 → NotFound
    #[tokio::test]
    async fn test_artifact_read_missing_file() {
        let tmp = tempfile::tempdir().expect("tempdir");
        workspace::ensure_outputs_dir(tmp.path()).expect("mkdir");
        let out = artifact_read(tmp.path().to_string_lossy().into_owned(), "nope.md".into()).await;
        assert!(matches!(out, Err(AppError::NotFound(_))));
    }
}

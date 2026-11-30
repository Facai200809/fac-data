// shared/workspace.rs：workspace 文件夹约定路径与目录工具。
// 职责：路径计算为纯函数（叶子模块合法），目录创建是唯一副作用，由 app 层调用；
//       store 不碰文件系统，符合"store 只管库"的边界。

use std::path::{Path, PathBuf};

use crate::shared::error::AppError;

/// workspace 约定产物目录：`<project.path>/.fac/outputs`
/// （AI 产物——报告、看板导出——的落盘位置，见 ADR-006；随 ADR-011 迁入 .fac）
pub fn outputs_dir(workspace: &Path) -> PathBuf {
    workspace.join(".fac").join("outputs")
}

/// 确保产物目录存在（已存在则幂等跳过）。常规时机：project_create 经
/// data::ensure_skeleton 一并创建；本函数供 agent 工具兜底（.fac 未初始化也可写产物）。
pub fn ensure_outputs_dir(workspace: &Path) -> Result<(), AppError> {
    let dir = outputs_dir(workspace);
    std::fs::create_dir_all(&dir)?;
    tracing::debug!(dir = %dir.display(), "workspace outputs 目录已就绪");
    Ok(())
}

/// 从路径末段提取默认项目名（空名兜底用）；无法提取末段时退化为完整路径字符串。
pub fn default_project_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 产物目录约定：<workspace>/.fac/outputs
    #[test]
    fn test_outputs_dir_convention() {
        assert_eq!(
            outputs_dir(Path::new("/tmp/demo")),
            PathBuf::from("/tmp/demo/.fac/outputs")
        );
    }

    /// 目录创建幂等：重复调用不报错
    #[test]
    fn test_ensure_outputs_dir_idempotent() {
        let root = std::env::temp_dir().join(format!("fac ws test {}", uuid::Uuid::new_v4().simple()));
        let ws = root.join("demo");
        ensure_outputs_dir(&ws).expect("首次创建应成功");
        ensure_outputs_dir(&ws).expect("重复创建应幂等");
        assert!(ws.join(".fac").join("outputs").is_dir());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 默认项目名取路径末段；无末段（根路径）时退化为完整路径字符串
    #[test]
    fn test_default_project_name_from_tail() {
        assert_eq!(default_project_name(Path::new("/Users/demo/Data/sales-2026")), "sales-2026");
        assert_eq!(default_project_name(Path::new("/")), "/");
    }
}

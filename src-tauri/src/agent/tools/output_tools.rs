// agent/tools/output_tools.rs：产物组 save_artifact。
// 把 AI 产物落盘 workspace 约定目录 `.facadata/outputs/`（ADR-006）并回传 ArtifactRef。
// filename 白名单校验拒绝任何路径成分——与 data::resolve 同属「路径收口」纪律，
// workspace 其余区域（用户数据文件）工具不可写（计划 06 要点 2）。

use std::sync::OnceLock;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::agent::tools::static_desc;
use crate::shared::error::AppError;
use crate::shared::tool::{ArtifactRef, Tool, ToolContext, ToolDesc, ToolOutput};
use crate::shared::workspace;

/// 产物类型默认值
fn default_kind() -> String {
    "report".to_string()
}

/// 合法产物类型（前端渲染分类用）
const VALID_KINDS: [&str; 4] = ["report", "dashboard", "chart", "data"];

/// save_artifact 入参
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SaveArtifactArgs {
    /// 落盘文件名（仅文件名，禁含路径分隔符与 `..`）
    filename: String,
    /// 文件全文内容
    content: String,
    /// 产物类型（report / dashboard / chart / data），默认 report
    #[serde(default = "default_kind")]
    kind: String,
}

/// 校验 filename：非空、不含路径分隔符、不为 "." 或 ".." → 否则 InvalidArgs。
/// pub(crate)：write_file（ack 组）复用同一收口，不复制第二份校验（计划 004 步骤 06）。
pub(crate) fn validate_filename(filename: &str) -> Result<(), AppError> {
    if filename.is_empty() || filename == "." || filename == ".." {
        return Err(AppError::InvalidArgs(format!(
            "文件名不合法: {filename}"
        )));
    }
    if filename.contains('/') || filename.contains('\\') {
        return Err(AppError::InvalidArgs(format!(
            "文件名仅允许纯文件名（禁含路径分隔符）: {filename}"
        )));
    }
    Ok(())
}

/// save_artifact：把产物内容写入 `.facadata/outputs/<filename>` 并回传 ArtifactRef
pub struct SaveArtifactTool;

static SAVE_ARTIFACT_DESC: OnceLock<ToolDesc> = OnceLock::new();

#[async_trait]
impl Tool for SaveArtifactTool {
    fn desc(&self) -> &ToolDesc {
        static_desc(
            &SAVE_ARTIFACT_DESC,
            "save_artifact",
            "把 AI 产物（报告 / 看板导出 / 图表配置 / 数据文件）保存到项目 workspace 的 .facadata/outputs/ 目录，返回落盘相对路径与产物类型。filename 只允许纯文件名（禁含路径分隔符）。",
            json!({
                "type": "object",
                "properties": {
                    "filename": {"type": "string", "description": "落盘文件名（仅文件名，禁含路径分隔符与 ..）"},
                    "content": {"type": "string", "description": "文件全文内容"},
                    "kind": {"type": "string", "enum": ["report", "dashboard", "chart", "data"], "description": "产物类型，默认 report"}
                },
                "required": ["filename", "content"],
                "additionalProperties": false
            }),
        )
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> Result<ToolOutput, AppError> {
        let a: SaveArtifactArgs = serde_json::from_value(args)
            .map_err(|e| AppError::InvalidArgs(format!("save_artifact 入参错误: {e}")))?;
        validate_filename(&a.filename)?;
        if !VALID_KINDS.contains(&a.kind.as_str()) {
            return Err(AppError::InvalidArgs(format!(
                "产物类型不合法（应为 report/dashboard/chart/data 之一）: {}",
                a.kind
            )));
        }
        workspace::ensure_outputs_dir(&ctx.workspace)?;
        let dir = workspace::outputs_dir(&ctx.workspace);
        let path = dir.join(&a.filename);
        let bytes = a.content.len();
        std::fs::write(&path, &a.content)?;
        let rel_path = format!(".facadata/outputs/{}", a.filename);
        tracing::info!(path = %rel_path, bytes, "AI 产物已落盘");
        Ok(ToolOutput {
            text: format!("产物已保存: {rel_path}（{bytes} 字节，类型 {}）", a.kind),
            artifacts: vec![ArtifactRef {
                path: rel_path,
                kind: a.kind,
            }],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// filename 校验：路径分隔符、..、空串均拒绝
    #[tokio::test]
    async fn test_save_artifact_rejects_unsafe_filename() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let tool = SaveArtifactTool;
        let ctx = ToolContext {
            workspace: tmp.path().to_path_buf(),
            runtime_dir: tmp.path().join("py-runtime"),
        };
        for bad in ["../escape.md", "a/b.md", "a\\b.md", "..", ".", ""] {
            let out = tool
                .execute(&ctx, json!({"filename": bad, "content": "x"}))
                .await
                .expect_err("must fail");
            assert!(matches!(out, AppError::InvalidArgs(_)), "case: {bad}");
        }
    }

    /// 非法产物类型拒绝
    #[tokio::test]
    async fn test_save_artifact_rejects_unknown_kind() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let tool = SaveArtifactTool;
        let ctx = ToolContext {
            workspace: tmp.path().to_path_buf(),
            runtime_dir: tmp.path().join("py-runtime"),
        };
        let out = tool
            .execute(
                &ctx,
                json!({"filename": "r.md", "content": "x", "kind": "movie"}),
            )
            .await
            .expect_err("must fail");
        assert!(matches!(out, AppError::InvalidArgs(_)));
    }

    /// 合法保存：写入 .facadata/outputs/ 并回传 ArtifactRef
    #[tokio::test]
    async fn test_save_artifact_writes_outputs_dir() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let tool = SaveArtifactTool;
        let ctx = ToolContext {
            workspace: tmp.path().to_path_buf(),
            runtime_dir: tmp.path().join("py-runtime"),
        };
        let out = tool
            .execute(
                &ctx,
                json!({"filename": "report.md", "content": "# hi", "kind": "report"}),
            )
            .await
            .expect("save ok");
        let saved = tmp.path().join(".facadata").join("outputs").join("report.md");
        assert_eq!(
            std::fs::read_to_string(&saved).expect("read"),
            "# hi"
        );
        assert_eq!(out.artifacts.len(), 1);
        assert_eq!(out.artifacts[0].path, ".facadata/outputs/report.md");
        assert_eq!(out.artifacts[0].kind, "report");
    }
}

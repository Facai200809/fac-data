// agent/tools/ack_tools.rs：ack 组 4 工具（ADR-007 修订版安全模型，沙箱已启用）。
// read_file / write_file：workspace 文件收口（全域只读 / 仅 outputs 可写）；
// run_js / run_python：嵌入式沙箱执行（agent/sandbox），网络开放、禁进程、
//                      文件访问限定项目路径（审计钩子/结构性缺失）。
// 注意：desc 是模型对工具的唯一理解来源——安全边界（result 约定、白名单、路径限制）
//       必须写进 desc（计划 004 步骤 06 要点 4）。

use std::sync::OnceLock;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::agent::sandbox;
use crate::agent::sandbox::FILE_READ_OUTPUT_MAX_CHARS;
use crate::agent::tools::static_desc;
use crate::data;
use crate::shared::error::AppError;
use crate::shared::tool::{ArtifactRef, Tool, ToolContext, ToolDesc, ToolOutput};
use crate::shared::workspace;

// ─────────────────────────── read_file ───────────────────────────

/// read_file 入参
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadFileArgs {
    path: String,
    /// 起始行（1-based，默认 1）
    #[serde(default)]
    offset: Option<usize>,
    /// 读取行数（默认读到文件尾）
    #[serde(default)]
    limit: Option<usize>,
}

/// workspace 内文件读取（全域只读，支持范围行读取）
pub struct ReadFileTool;

static READ_FILE_DESC: OnceLock<ToolDesc> = OnceLock::new();

#[async_trait]
impl Tool for ReadFileTool {
    fn desc(&self) -> &ToolDesc {
        static_desc(
            &READ_FILE_DESC,
            "read_file",
            "读取项目 workspace 内文件内容（文本，UTF-8）。全域只读：数据源文件与 .facadata/outputs 均可读。path 为 workspace 相对路径；大文件用 offset（起始行，1-based）+ limit（行数）做范围读取。输出首行为 [meta] 头（文件总行数、字节数、本次切片起止行、是否截断），据此规划后续 offset/limit。",
            json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "workspace 内相对路径，如 sales/2026.csv 或 .facadata/outputs/report.md"},
                    "offset": {"type": "integer", "description": "起始行号（1-based，默认 1）"},
                    "limit": {"type": "integer", "description": "读取行数（默认读到文件尾）"}
                },
                "required": ["path"],
                "additionalProperties": false
            }),
        )
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> Result<ToolOutput, AppError> {
        let a: ReadFileArgs = serde_json::from_value(args)
            .map_err(|e| AppError::InvalidArgs(format!("read_file 入参错误: {e}")))?;
        // 路径收口复用 data::resolve：防穿越 / 防绝对路径 / 防符号链接逃逸（单点收口）
        let path = data::resolve(&ctx.workspace, &a.path)?;
        let meta = std::fs::metadata(&path)?;
        if meta.len() > sandbox::FILE_READ_MAX_BYTES {
            return Err(AppError::Sandbox(format!(
                "文件过大（{} 字节，上限 {}），请先用 query_data 等工具获取结构化内容",
                meta.len(),
                sandbox::FILE_READ_MAX_BYTES
            )));
        }
        let content = std::fs::read_to_string(&path)?;
        let bytes = meta.len();
        let lines: Vec<&str> = content.lines().collect();
        let total = lines.len();

        // 范围行读取：offset/limit 缺省时全文
        let offset = a.offset.unwrap_or(1);
        let limit = a.limit.unwrap_or(total);
        if offset < 1 {
            return Err(AppError::InvalidArgs("offset 从 1 开始".to_string()));
        }
        if a.offset.is_some() && a.offset.unwrap_or(1) > total {
            return Err(AppError::InvalidArgs(format!(
                "offset 超出文件行数（共 {total} 行）"
            )));
        }
        let start = (offset - 1).min(total);
        let end = (offset - 1 + limit).min(total);
        let selected = if total == 0 {
            String::new()
        } else {
            lines[start..end].join("\n")
        };
        // meta 头：规模 + 实际切片位置 + 截断标记（模型据此规划 offset/limit 分页）
        let (body, truncated) = truncate_read_output(&selected, FILE_READ_OUTPUT_MAX_CHARS);
        let meta = format!(
            "[meta] lines={total} bytes={bytes} start={} end={} truncated={truncated}",
            if total == 0 { 0 } else { start + 1 },
            end
        );
        Ok(ToolOutput::text_only(format!("{meta}\n{body}")))
    }
}

/// read_file 输出长度限制：超 FILE_READ_OUTPUT_MAX_CHARS 按行边界截断，
/// 截断标记返回给 meta 头，末尾附提示引导模型用 offset/limit 范围读取
/// （2026-11-20 用户决策）
fn truncate_read_output(text: &str, max_chars: usize) -> (String, bool) {
    if text.chars().count() <= max_chars {
        return (text.to_string(), false);
    }
    let mut cut = text
        .char_indices()
        .nth(max_chars)
        .map(|(i, _)| i)
        .unwrap_or(text.len());
    // 回退到最近行边界，避免截断出半行
    if let Some(pos) = text[..cut].rfind('\n') {
        cut = pos;
    }
    (
        format!(
            "{}\n\n[输出超长已截断，请使用 offset/limit 参数分批范围读取]",
            &text[..cut]
        ),
        true,
    )
}

// ─────────────────────────── write_file ───────────────────────────

/// write_file 入参
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WriteFileArgs {
    filename: String,
    content: String,
    /// 范围替换起始行（1-based，含）；与 endLine 必须同时出现
    #[serde(default)]
    start_line: Option<usize>,
    /// 范围替换结束行（1-based，含）；被替换区间整体换成 content
    #[serde(default)]
    end_line: Option<usize>,
}

/// workspace 内文件写入（仅限 .facadata/outputs 目录，支持范围行替换）
pub struct WriteFileTool;

static WRITE_FILE_DESC: OnceLock<ToolDesc> = OnceLock::new();

#[async_trait]
impl Tool for WriteFileTool {
    fn desc(&self) -> &ToolDesc {
        static_desc(
            &WRITE_FILE_DESC,
            "write_file",
            "向 workspace 的 .facadata/outputs/ 目录写入文件（仅文件名，禁路径分隔符）。缺省整体写入；指定 startLine/endLine（1-based，含端点）时把该行区间整体替换为 content（配合 read_file 范围读取做局部修改）。返回落盘相对路径。",
            json!({
                "type": "object",
                "properties": {
                    "filename": {"type": "string", "description": "落盘文件名（仅文件名，禁含路径分隔符与 ..）"},
                    "content": {"type": "string", "description": "写入内容；范围替换时为替换后的区间全文"},
                    "startLine": {"type": "integer", "description": "替换起始行（1-based，含），须与 endLine 同时提供"},
                    "endLine": {"type": "integer", "description": "替换结束行（1-based，含）"}
                },
                "required": ["filename", "content"],
                "additionalProperties": false
            }),
        )
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> Result<ToolOutput, AppError> {
        let a: WriteFileArgs = serde_json::from_value(args)
            .map_err(|e| AppError::InvalidArgs(format!("write_file 入参错误: {e}")))?;
        // 复用 save_artifact 的 filename 校验（pub(crate) 提取共用，不复制第二份）
        crate::agent::tools::output_tools::validate_filename(&a.filename)?;
        workspace::ensure_outputs_dir(&ctx.workspace)?;
        let dir = workspace::outputs_dir(&ctx.workspace);
        let path = dir.join(&a.filename);

        // 范围行替换：startLine/endLine 同时提供才生效；否则整体写入
        let final_content = match (a.start_line, a.end_line) {
            (None, None) => a.content.clone(),
            (Some(start), Some(end)) => {
                if start < 1 || end < start {
                    return Err(AppError::InvalidArgs(format!(
                        "行区间非法（start={start}, end={end}，均需 ≥1 且 end ≥ start）"
                    )));
                }
                if !path.exists() {
                    return Err(AppError::InvalidArgs(
                        "范围行替换的目标文件不存在，请先整体写入".to_string(),
                    ));
                }
                let existing = std::fs::read_to_string(&path)?;
                let had_trailing_newline = existing.ends_with('\n');
                let mut lines: Vec<&str> = existing.lines().collect();
                if end > lines.len() {
                    return Err(AppError::InvalidArgs(format!(
                        "end={end} 超出文件行数（共 {} 行）",
                        lines.len()
                    )));
                }
                // 区间整体替换为 content（去掉末尾换行后按行拆分，避免引入空尾行）
                let content_lines: Vec<&str> =
                    a.content.trim_end_matches('\n').split('\n').collect();
                lines.splice(start - 1..end, content_lines);
                let mut out = lines.join("\n");
                if had_trailing_newline {
                    out.push('\n');
                }
                out
            }
            (Some(_), None) | (None, Some(_)) => {
                return Err(AppError::InvalidArgs(
                    "startLine 与 endLine 必须同时提供（省略则整体写入）".to_string(),
                ));
            }
        };

        let bytes = final_content.len();
        std::fs::write(&path, &final_content)?;
        let rel_path = format!(".facadata/outputs/{}", a.filename);
        tracing::info!(path = %rel_path, bytes, "ack write_file 落盘");
        Ok(ToolOutput {
            text: format!("已写入 {rel_path}（{bytes} 字节）"),
            artifacts: vec![ArtifactRef {
                path: rel_path,
                kind: "data".to_string(),
            }],
        })
    }
}

// ─────────────────────────── run_js ───────────────────────────

/// run_js 入参
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RunJsArgs {
    code: String,
}

/// JS 沙箱脚本执行（rquickjs，fetch 已注入）
pub struct RunJsTool;

static RUN_JS_DESC: OnceLock<ToolDesc> = OnceLock::new();

#[async_trait]
impl Tool for RunJsTool {
    fn desc(&self) -> &ToolDesc {
        static_desc(
            &RUN_JS_DESC,
            "run_js",
            "在 JS 沙箱中执行脚本并返回结果。可用 fetch(url, options) 发起 HTTP 请求（返回 {status, ok, headers, body}，支持 await）；无模块系统、无文件与进程 API。把最终结果直接赋值给预声明变量 result（如 result = [...]；不要用 var/let 重新声明它），其他变量需先声明（脚本运行于严格模式）；console.log 输出一并返回。",
            json!({
                "type": "object",
                "properties": {
                    "code": {"type": "string", "description": "JS 脚本源码；把最终结果赋值给顶层变量 result"}
                },
                "required": ["code"],
                "additionalProperties": false
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> Result<ToolOutput, AppError> {
        let a: RunJsArgs = serde_json::from_value(args)
            .map_err(|e| AppError::InvalidArgs(format!("run_js 入参错误: {e}")))?;
        let out = sandbox::js::run(&a.code).await?;
        let result_text = match &out.result {
            Some(v) => serde_json::to_string(v)
                .map_err(|e| AppError::Internal(format!("result 序列化失败: {e}")))?,
            None => "（未定义）".to_string(),
        };
        Ok(ToolOutput::text_only(format!(
            "console 输出:\n{}\n返回值: {}",
            out.console, result_text
        )))
    }
}

// ─────────────────────────── run_python ───────────────────────────

/// run_python 入参
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RunPythonArgs {
    code: String,
}

/// Python 沙箱脚本执行（pyo3，审计钩子 + 白名单自动安装）
pub struct RunPythonTool;

static RUN_PYTHON_DESC: OnceLock<ToolDesc> = OnceLock::new();

#[async_trait]
impl Tool for RunPythonTool {
    fn desc(&self) -> &ToolDesc {
        static_desc(
            &RUN_PYTHON_DESC,
            "run_python",
            "在 Python 沙箱中执行脚本并返回结果。完整 Python 环境：stdlib 全量可用、网络开放；文件读写限定项目路径内、禁止执行进程/shell 命令（审计钩子拦截）；第三方包仅限内置白名单（白名单内缺失包自动安装，白名单外包不可用）。stdout 输出与顶层 result 变量（JSON 序列化）作为返回内容。",
            json!({
                "type": "object",
                "properties": {
                    "code": {"type": "string", "description": "Python 脚本源码；把最终结果赋值给顶层变量 result"}
                },
                "required": ["code"],
                "additionalProperties": false
            }),
        )
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> Result<ToolOutput, AppError> {
        let a: RunPythonArgs = serde_json::from_value(args)
            .map_err(|e| AppError::InvalidArgs(format!("run_python 入参错误: {e}")))?;
        // 预扫描 → 白名单内缺失包提前安装（应用侧 uv），白名单外三方模块快速拒绝
        for module in sandbox::whitelist::scan_py_imports(&a.code) {
            if sandbox::whitelist::find_package(&module).is_some() {
                let pkg = sandbox::whitelist::find_package(&module)
                    .expect("上一步已判定命中白名单");
                sandbox::installer::ensure_package(&ctx.runtime_dir, pkg).await?;
            }
        }
        let out = sandbox::py::run(&ctx.workspace, &ctx.runtime_dir, &a.code).await?;
        let result_text = match &out.result {
            Some(v) => serde_json::to_string(v)
                .map_err(|e| AppError::Internal(format!("result 序列化失败: {e}")))?,
            None => "（未定义）".to_string(),
        };
        Ok(ToolOutput::text_only(format!(
            "stdout 输出:\n{}\n返回值: {}",
            out.stdout, result_text
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    /// read_file：合法路径读取成功
    #[tokio::test]
    async fn test_read_file_ok() {
        let tmp = tempdir().expect("tempdir");
        std::fs::create_dir_all(tmp.path().join("sub")).expect("mkdir");
        std::fs::write(tmp.path().join("sub/a.csv"), "id,name\n1,x\n").expect("write");
        let ctx = ToolContext {
            workspace: tmp.path().to_path_buf(),
            runtime_dir: tmp.path().join("py-runtime"),
        };
        let out = ReadFileTool
            .execute(&ctx, json!({"path": "sub/a.csv"}))
            .await
            .expect("read ok");
        assert!(out.text.contains("id,name"));
    }

    /// read_file 范围行读取：offset/limit 切片生效（1-based，含端点），meta 头回显切片位置
    #[tokio::test]
    async fn test_read_file_range_lines() {
        let tmp = tempdir().expect("tempdir");
        std::fs::write(tmp.path().join("a.txt"), "l1\nl2\nl3\nl4\nl5\n").expect("write");
        let ctx = ToolContext {
            workspace: tmp.path().to_path_buf(),
            runtime_dir: tmp.path().join("py-runtime"),
        };
        let out = ReadFileTool
            .execute(&ctx, json!({"path": "a.txt", "offset": 2, "limit": 2}))
            .await
            .expect("read ok");
        assert!(out.text.contains("\nl2\nl3"), "text: {}", out.text);
        assert!(out.text.contains("lines=5"), "meta lines: {}", out.text);
        assert!(out.text.contains("start=2 end=3"), "meta slice: {}", out.text);
        assert!(out.text.contains("truncated=false"), "meta truncated: {}", out.text);
        // offset 超界拒绝
        let err = ReadFileTool
            .execute(&ctx, json!({"path": "a.txt", "offset": 9}))
            .await
            .expect_err("must fail");
        assert!(matches!(err, AppError::InvalidArgs(ref m) if m.contains("超出文件行数")));
    }

    /// read_file 输出超长：按行边界截断、meta 标记 truncated=true 并附范围读取提示
    #[tokio::test]
    async fn test_read_file_truncate_hint() {
        let tmp = tempdir().expect("tempdir");
        // 生成远超上限的长行文件
        let line = "x".repeat(500);
        let body: Vec<String> = (0..200).map(|i| format!("{i}:{line}")).collect();
        std::fs::write(tmp.path().join("big.txt"), body.join("\n")).expect("write");
        let ctx = ToolContext {
            workspace: tmp.path().to_path_buf(),
            runtime_dir: tmp.path().join("py-runtime"),
        };
        let out = ReadFileTool
            .execute(&ctx, json!({"path": "big.txt"}))
            .await
            .expect("read ok");
        assert!(out.text.starts_with("[meta] lines=200"), "meta head: {}", out.text);
        assert!(out.text.contains("truncated=true"), "meta truncated missing");
        assert!(out.text.contains("输出超长已截断"), "hint missing");
        assert!(out.text.contains("offset/limit"), "guide missing");
        // 截断后长度受限
        assert!(out.text.chars().count() < FILE_READ_OUTPUT_MAX_CHARS + 400);
    }

    /// write_file 范围行替换：区间整体替换、尾换行保留、end 超界拒绝
    #[tokio::test]
    async fn test_write_file_range_replace() {
        let tmp = tempdir().expect("tempdir");
        let ctx = ToolContext {
            workspace: tmp.path().to_path_buf(),
            runtime_dir: tmp.path().join("py-runtime"),
        };
        WriteFileTool
            .execute(&ctx, json!({"filename": "f.txt", "content": "a\nb\nc\nd\n"}))
            .await
            .expect("initial write");
        WriteFileTool
            .execute(&ctx, json!({"filename": "f.txt", "content": "X1\nX2", "startLine": 2, "endLine": 3}))
            .await
            .expect("range replace");
        assert_eq!(
            std::fs::read_to_string(tmp.path().join(".facadata").join("outputs").join("f.txt"))
                .expect("read"),
            "a\nX1\nX2\nd\n"
        );
        // 仅提供 startLine 拒绝
        let err = WriteFileTool
            .execute(&ctx, json!({"filename": "f.txt", "content": "x", "startLine": 1}))
            .await
            .expect_err("must fail");
        assert!(matches!(err, AppError::InvalidArgs(ref m) if m.contains("同时提供")));
        // end 超界拒绝
        let err = WriteFileTool
            .execute(&ctx, json!({"filename": "f.txt", "content": "x", "startLine": 1, "endLine": 9}))
            .await
            .expect_err("must fail");
        assert!(matches!(err, AppError::InvalidArgs(ref m) if m.contains("超出文件行数")));
        // 目标不存在拒绝
        let err = WriteFileTool
            .execute(&ctx, json!({"filename": "g.txt", "content": "x", "startLine": 1, "endLine": 1}))
            .await
            .expect_err("must fail");
        assert!(matches!(err, AppError::InvalidArgs(ref m) if m.contains("不存在")));
    }

    /// read_file：穿越与绝对路径拒绝（data::resolve 收口）
    #[tokio::test]
    async fn test_read_file_rejects_escape() {
        let tmp = tempdir().expect("tempdir");
        let ctx = ToolContext {
            workspace: tmp.path().to_path_buf(),
            runtime_dir: tmp.path().join("py-runtime"),
        };
        for bad in ["../x.txt", "/etc/passwd"] {
            let err = ReadFileTool
                .execute(&ctx, json!({"path": bad}))
                .await
                .expect_err("must fail");
            assert!(matches!(err, AppError::InvalidPath(_)), "case: {bad}");
        }
    }

    /// write_file：仅文件名校验复用；写入落 outputs 目录并回 artifact
    #[tokio::test]
    async fn test_write_file_outputs_only() {
        let tmp = tempdir().expect("tempdir");
        let ctx = ToolContext {
            workspace: tmp.path().to_path_buf(),
            runtime_dir: tmp.path().join("py-runtime"),
        };
        for bad in ["../escape.md", "a/b.md", "..", ""] {
            let err = WriteFileTool
                .execute(&ctx, json!({"filename": bad, "content": "x"}))
                .await
                .expect_err("must fail");
            assert!(matches!(err, AppError::InvalidArgs(_)), "case: {bad}");
        }
        let out = WriteFileTool
            .execute(&ctx, json!({"filename": "note.txt", "content": "hello"}))
            .await
            .expect("write ok");
        assert_eq!(out.artifacts.len(), 1);
        assert_eq!(out.artifacts[0].path, ".facadata/outputs/note.txt");
        assert_eq!(
            std::fs::read_to_string(
                tmp.path().join(".facadata").join("outputs").join("note.txt")
            )
            .expect("read"),
            "hello"
        );
    }

    /// run_js：基础执行 + console + result
    #[tokio::test]
    async fn test_run_js_tool() {
        let tmp = tempdir().expect("tempdir");
        let ctx = ToolContext {
            workspace: tmp.path().to_path_buf(),
            runtime_dir: tmp.path().join("py-runtime"),
        };
        let out = RunJsTool
            .execute(&ctx, json!({"code": "console.log('hi'); result = 6 * 7"}))
            .await
            .expect("run ok");
        assert!(out.text.contains("42"));
        assert!(out.text.contains("hi"));
    }

    /// run_js：入参错误归 InvalidArgs
    #[tokio::test]
    async fn test_run_js_bad_args() {
        let tmp = tempdir().expect("tempdir");
        let ctx = ToolContext {
            workspace: tmp.path().to_path_buf(),
            runtime_dir: tmp.path().join("py-runtime"),
        };
        let err = RunJsTool
            .execute(&ctx, json!({"script": "1"}))
            .await
            .expect_err("must fail");
        assert!(matches!(err, AppError::InvalidArgs(_)));
    }
}

// agent/tools/ack_tools.rs：ack 组 4 工具骨架（ADR-007 首包范围边界）。
// desc 完整定义（含「当前版本未启用」说明），execute 统一返回未启用错误。
// 沙箱落地时仅替换 execute 实现，desc 与注册逻辑不动（plan 07 要点 2）。
// 注意：本组工具**不注册**进任何场景（builtin_tools 不含本模块）——
// 注册会让模型尝试调用并收到失败，浪费轮次且误导。

use std::sync::OnceLock;

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::agent::tools::static_desc;
use crate::shared::error::AppError;
use crate::shared::tool::{Tool, ToolContext, ToolDesc, ToolOutput};

/// ack 组统一未启用错误信息（沙箱整体另立计划交付）
fn not_enabled() -> AppError {
    AppError::Internal("ack 工具包尚未启用：脚本沙箱能力将在后续版本提供".to_string())
}

// ─────────────────────────── read_file ───────────────────────────

/// workspace 内文件读取（限定 .facadata/outputs 与数据文件）
pub struct ReadFileTool;

static READ_FILE_DESC: OnceLock<ToolDesc> = OnceLock::new();

#[async_trait]
impl Tool for ReadFileTool {
    fn desc(&self) -> &ToolDesc {
        static_desc(
            &READ_FILE_DESC,
            "read_file",
            "读取 workspace 内文件内容（当前版本未启用）。限定 .facadata/outputs 产物文件与数据源文件。",
            json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "workspace 内相对路径"}
                },
                "required": ["path"],
                "additionalProperties": false
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, _args: Value) -> Result<ToolOutput, AppError> {
        Err(not_enabled())
    }
}

// ─────────────────────────── write_file ───────────────────────────

/// workspace 内文件写入（限定 outputs 目录）
pub struct WriteFileTool;

static WRITE_FILE_DESC: OnceLock<ToolDesc> = OnceLock::new();

#[async_trait]
impl Tool for WriteFileTool {
    fn desc(&self) -> &ToolDesc {
        static_desc(
            &WRITE_FILE_DESC,
            "write_file",
            "向 workspace 的 outputs 目录写入文件（当前版本未启用）。",
            json!({
                "type": "object",
                "properties": {
                    "filename": {"type": "string", "description": "落盘文件名"},
                    "content": {"type": "string", "description": "文件全文内容"}
                },
                "required": ["filename", "content"],
                "additionalProperties": false
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, _args: Value) -> Result<ToolOutput, AppError> {
        Err(not_enabled())
    }
}

// ─────────────────────────── run_js ───────────────────────────

/// JS 沙箱脚本执行（rquickjs，白名单库）
pub struct RunJsTool;

static RUN_JS_DESC: OnceLock<ToolDesc> = OnceLock::new();

#[async_trait]
impl Tool for RunJsTool {
    fn desc(&self) -> &ToolDesc {
        static_desc(
            &RUN_JS_DESC,
            "run_js",
            "在 JS 沙箱中执行脚本并返回结果（当前版本未启用；上线后仅支持白名单库）。",
            json!({
                "type": "object",
                "properties": {
                    "code": {"type": "string", "description": "JS 脚本源码"}
                },
                "required": ["code"],
                "additionalProperties": false
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, _args: Value) -> Result<ToolOutput, AppError> {
        Err(not_enabled())
    }
}

// ─────────────────────────── run_python ───────────────────────────

/// Python 沙箱脚本执行（pyo3，白名单库）
pub struct RunPythonTool;

static RUN_PYTHON_DESC: OnceLock<ToolDesc> = OnceLock::new();

#[async_trait]
impl Tool for RunPythonTool {
    fn desc(&self) -> &ToolDesc {
        static_desc(
            &RUN_PYTHON_DESC,
            "run_python",
            "在 Python 沙箱中执行脚本并返回结果（当前版本未启用；上线后仅支持白名单库）。",
            json!({
                "type": "object",
                "properties": {
                    "code": {"type": "string", "description": "Python 脚本源码"}
                },
                "required": ["code"],
                "additionalProperties": false
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, _args: Value) -> Result<ToolOutput, AppError> {
        Err(not_enabled())
    }
}

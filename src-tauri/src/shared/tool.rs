// shared/tool.rs：统一工具抽象（ADR-007）。
// 职责：定义 builtin / MCP / 未来 Skill 三类来源同构实现的 Tool trait 及其协议类型；
//       循环层只认识本抽象。放 shared 的原因：ext 只允许依赖 shared（架构白名单），
//       又必须实现同一 trait 才能同构接入（决策依据 decisions/007-unified-tool-system.md）。

use std::path::PathBuf;

use async_trait::async_trait;
use serde::Serialize;
use serde_json::Value;

use crate::shared::error::AppError;

/// 工具描述：给模型看的「名称 + 描述 + JSON Schema 参数定义」，
/// 与 genai function calling 协议天然对齐（ADR-008），序列化无转换损耗。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDesc {
    /// 工具名，全局唯一（注册表保证；外部来源与 builtin 冲突时外部优先）
    pub name: String,
    pub description: String,
    /// JSON Schema（object 类型）：既是模型协议的入参定义，也是工具使用文档
    pub parameters: Value,
}

/// 产物引用：工具产出落盘 workspace 后回传给模型的定位信息（相对路径）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactRef {
    /// workspace 内相对路径（POSIX 分隔符），如 `.facadata/outputs/report.md`
    pub path: String,
    /// 产物类型（report / dashboard / chart / data），前端渲染分类用
    pub kind: String,
}

/// 工具执行结果：text 回传模型；artifacts 指向 workspace 落盘文件
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolOutput {
    pub text: String,
    pub artifacts: Vec<ArtifactRef>,
}

impl ToolOutput {
    /// 纯文本结果（绝大多数工具的形态）
    pub fn text_only(text: impl Into<String>) -> Self {
        ToolOutput {
            text: text.into(),
            artifacts: Vec::new(),
        }
    }
}

/// 工具执行上下文：由循环层构造后传入。
/// 本期仅含 workspace 根目录；master loop（ADR-008）落地后按需扩展（会话 id、取消令牌等）。
#[derive(Debug, Clone)]
pub struct ToolContext {
    /// 项目 workspace 文件夹绝对路径（project.path）
    pub workspace: PathBuf,
    /// 沙箱运行时根目录（应用级，跨项目共享；py venv 挂在其下，ack 组使用）
    pub runtime_dir: PathBuf,
}

/// 统一工具抽象（ADR-007）：builtin / MCP / 未来 Skill 三类来源同构实现本 trait，
/// 循环层只认识本抽象。
#[async_trait]
pub trait Tool: Send + Sync {
    /// 工具描述（注册表与模型协议共用）
    fn desc(&self) -> &ToolDesc;

    /// 执行入口：入参 JSON（符合 desc.parameters）→ 出参结构化结果。
    /// 单工具失败以 Err 返回，由调用方（循环/注册表）决定降级策略。
    async fn execute(&self, ctx: &ToolContext, args: Value) -> Result<ToolOutput, AppError>;
}

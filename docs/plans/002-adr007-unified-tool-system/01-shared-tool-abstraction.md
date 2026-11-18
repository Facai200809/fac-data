# 步骤 01：Cargo 依赖 + shared 统一 Tool 抽象

> 文件：`src-tauri/Cargo.toml`、`src-tauri/src/shared/error.rs`、`src-tauri/src/shared/tool.rs`（新建）、`src-tauri/src/shared/mod.rs`
> 依赖：无

---

## 目标

定义全体系唯一工具抽象 `Tool`（下沉 `shared`，见设计要点 1），并补齐 data/analysis 最小能力所需的依赖与错误变体。

---

## 模块结构

```
src-tauri/
├── Cargo.toml              ← 追加 calamine / csv（dev: tempfile）
└── src/shared/
    ├── mod.rs              ← 扩展：pub mod tool; pub use tool::{...}
    ├── error.rs            ← 扩展：4 个新变体
    └── tool.rs             ← 新建
```

---

## 核心定义

### Cargo.toml 追加

```toml
[dependencies]
calamine = "0.26"    # Excel 解析（data 模块专用）
csv = "1"            # CSV 解析（data 模块专用）

[dev-dependencies]
tempfile = "3"       # 测试 fixture workspace 构造
```

### shared/error.rs 新变体

```rust
pub enum AppError {
    // ……既有 Db / NotFound / DuplicatePath / InvalidPath / Io ……
    /// 工具入参不合法（schema 校验失败、未知参数、取值超界）
    #[error("参数不合法: {0}")]
    InvalidArgs(String),
    /// 数据文件解析失败（格式损坏、编码异常、超出大小上限）
    #[error("数据格式错误: {0}")]
    DataFormat(String),
    /// 扩展连接（MCP server 等）通信失败
    #[error("扩展连接错误: {0}")]
    Ext(String),
    /// 其余执行期失败（能力未启用等）
    #[error("内部错误: {0}")]
    Internal(String),
}
```

`code()` 同步补齐：`invalid_args` / `data_format` / `ext` / `internal`。

### shared/tool.rs

```rust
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
    pub fn text_only(text: impl Into<String>) -> Self { /* ... */ }
}

/// 工具执行上下文：由循环层构造后传入。
/// 本计划仅含 workspace 根目录；master loop 落地后按需扩展（会话 id、取消令牌等）。
#[derive(Debug, Clone)]
pub struct ToolContext {
    /// 项目 workspace 文件夹绝对路径（project.path）
    pub workspace: PathBuf,
}

/// 统一工具抽象（ADR-007）：builtin / MCP / 未来 Skill 三类来源同构实现本 trait，
/// 循环层只认识本抽象。放 shared 的原因：ext 只允许依赖 shared（架构白名单），
/// 又必须实现同一 trait 才能同构接入。
#[async_trait]
pub trait Tool: Send + Sync {
    /// 工具描述（注册表与模型协议共用）
    fn desc(&self) -> &ToolDesc;
    /// 执行入口：入参 JSON（符合 desc.parameters）→ 出参结构化结果。
    /// 单工具失败以 Err 返回，由调用方（循环/注册表）决定降级策略。
    async fn execute(&self, ctx: &ToolContext, args: Value) -> Result<ToolOutput, AppError>;
}
```

---

## 调用关系

```
shared::tool::Tool（trait，零依赖叶子）
   ▲                ▲                ▲
   │ 实现           │ 实现           │ 实现
agent::tools::*   ext::mcp::McpTool   （未来 Skill）
   │ 调用底层
   ▼
data / analysis 公开 API ──▶ shared::error::AppError
```

---

## 设计要点

1. **Tool 抽象下沉 shared（用户决策）**：设计文档原把 `tool.rs` 放 agent 内，但架构白名单规定 ext 只能依赖 shared，而 ADR-007 要求 ext 把 MCP 工具适配成"同一个 Tool 抽象"——ext 无法 `use crate::agent`。下沉 shared 后 ext 直接实现 trait，零适配层、真同构；代价是 shared 新增 async-trait 依赖（Cargo.toml 已有）。设计文档的同步修订在步骤 09 执行。
2. **ToolContext 最小化**：只含 workspace 路径。不持有 store 的 Project 实体（coding-rule §4：实体类型不出 store 边界）；后续 master loop 需要会话/取消语义时再扩展字段，属加字段而非改协议。
3. **ToolOutput 带 artifacts**：与 ADR-006「大结果落盘、库里/回传存引用」的思路对齐，工具协议从第一天就支持产物引用，save_artifact（步骤 06）是首个使用者。
4. **错误变体按语义新增而非复用 Io/NotFound**：InvalidArgs 是工具协议层高频错误（模型可能给出不合 schema 的参数），DataFormat/Ext/Internal 供 data/analysis/ext 精确归类，前端可按 code 做分支提示。

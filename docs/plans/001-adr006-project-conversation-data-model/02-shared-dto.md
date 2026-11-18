# 步骤 02：shared 公共错误、三层模型 DTO 与 workspace 约定工具

> 文件：`src-tauri/src/shared/error.rs`（新建）、`src-tauri/src/shared/dto/mod.rs` + `src-tauri/src/shared/dto/chat.rs`（新建）、`src-tauri/src/shared/workspace.rs`（新建）、`src-tauri/src/shared/mod.rs`（扩展）
> 依赖：无（与步骤 01 可并行）

---

## 目标

定义跨模块公共错误枚举 `AppError`、三层会话模型的 IPC DTO（入参/出参）与 workspace 目录约定工具。实体类型不出 `store` 边界，DTO 是 app / store / 前端三方共享的唯一数据面。

---

## 模块结构

```
src-tauri/src/shared/
├── mod.rs          ← 扩展：pub mod error; pub mod dto; pub mod workspace;
├── error.rs        ← 新建
├── dto/
│   ├── mod.rs      ← 新建：pub mod chat; pub use chat::*;
│   └── chat.rs     ← 新建
└── workspace.rs    ← 新建
```

---

## 核心定义

### shared/error.rs

```rust
use serde::Serialize;

/// 应用统一公共错误。跨模块边界（store → app → 前端）只传递本类型。
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("数据库错误: {0}")]
    Db(String),
    #[error("资源不存在: {0}")]
    NotFound(String),
    #[error("项目路径已存在: {0}")]
    DuplicatePath(String),
    #[error("路径无效: {0}")]
    InvalidPath(String),
    #[error("文件系统错误: {0}")]
    Io(String),
}

/// Tauri command 出参错误需 Serialize：序列化为 { code, message } 结构给前端 lib 层包装。
impl Serialize for AppError { /* code 取变体名 snake_case，message 取 Display */ }

/// sea-orm::DbError → AppError::Db 的 From 转换，service 层可用 `?` 直传。
impl From<sea_orm::DbErr> for AppError { /* ... */ }
impl From<std::io::Error> for AppError { /* ... */ }
```

### shared/dto/chat.rs（字段与设计文档 §3.1 一致，camelCase 序列化）

```rust
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

macro_rules! camel { /* 统一 #[serde(rename_all = "camelCase")]，伪代码占位 */ }

/// 项目出参
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDto {
    pub id: String,
    pub name: String,
    /// workspace 文件夹绝对路径
    pub path: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// 会话出参
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ConversationDto {
    pub id: String,
    pub project_id: String,
    pub title: String,
    /// genai resolver 形式，如 "deepseek:deepseek-chat"；一期前端不可改，字段先行
    pub model: String,
    /// active | archived
    pub status: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// 消息出参
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct MessageDto {
    pub id: String,
    pub conversation_id: String,
    pub seq: i64,
    /// system | user | assistant | tool | summary
    pub role: String,
    pub content: String,
    /// 模型发起的工具调用数组；user 消息恒为 null
    pub tool_calls: Option<Value>,
    /// role=tool 时对应的调用 id
    pub tool_call_id: Option<String>,
    /// complete | truncated
    pub status: String,
    /// 仅 role=summary：压缩检查点覆盖到的最大 seq（ADR-009 预留）
    pub compacted_upto_seq: Option<i64>,
    pub created_at: DateTime<Utc>,
}

// ---- IPC 入参 ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateProjectInput {
    /// workspace 文件夹绝对路径（服务端校验存在 + 唯一）
    pub path: String,
    /// 展示名；为空时服务端取 path 末级目录名兜底
    pub name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProjectInput {
    pub id: String,
    pub name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateConversationInput {
    pub project_id: String,
    /// 为空时默认"新对话"
    pub title: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListMessagesInput {
    pub conversation_id: String,
    /// 分页游标：只取 seq < before_seq 的消息；None 表示从最新往回取
    pub before_seq: Option<i64>,
    /// 默认 100，上限 500
    pub limit: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppendMessageInput {
    pub conversation_id: String,
    /// 一期 IPC 仅接受 user（assistant/tool 由后续 master loop 旁路写入）
    pub content: String,
}
```

### shared/workspace.rs

```rust
use std::path::{Path, PathBuf};

/// workspace 约定产物目录：`<project.path>/.facadata/outputs`
pub fn outputs_dir(workspace: &Path) -> PathBuf { /* ... */ }

/// 确保产物目录存在（project_create 时调用；已存在则幂等跳过）。
pub fn ensure_outputs_dir(workspace: &Path) -> Result<(), crate::shared::error::AppError> { /* ... */ }

/// 从路径末段提取默认项目名（空名兜底用）。
pub fn default_project_name(path: &Path) -> String { /* ... */ }
```

### shared/mod.rs 追加导出

```rust
pub mod dto;
pub mod error;
pub mod workspace;
```

---

## 调用关系

```
shared::error::AppError ◀── 被所有模块的 Result 传播使用（本计划全部步骤）
shared::dto::chat      ◀── 05 service 出入参 ──▶ 06 app command ──▶ 07 前端 types/chat.ts 镜像
shared::workspace      ◀── 06 project_create 调 ensure_outputs_dir
```

---

## 设计要点

1. **DTO 与实体分离**：coding-rule §4 要求实体类型不出 store 边界；`shared::dto` 是 store / app / 前端唯一共享数据面，后续换双库（ADR-006 修订路径）时 DTO 不动。
2. **错误统一 AppError 并实现 Serialize**：Tauri command 的 Err 分支直接序列化到前端，前端 `lib/chat.ts` 据此包装带语义错误，避免原始 DbErr 字符串裸抛 UI。
3. **字段与设计文档 §3.1 逐一对齐**：`tool_calls` / `tool_call_id` / `status` / `compacted_upto_seq` 本期无写入来源，但建表与 DTO 先行——这是 ADR-006"一次持久化服务循环/回放/渲染三方"的结构承诺，避免 ADR-008 接入时再改表。
4. **AppendMessageInput 一期只含 user 消息**：role 固定由服务端写入 `user`，不给前端开口子写 assistant/tool（master loop 旁路持久化是唯一合法来源，防前端伪造会话历史）。
5. **workspace 工具放 shared**：路径计算是纯函数（叶子模块合法），目录创建是唯一副作用且被 app 层调用；store 不碰文件系统，符合"store 只管库"的边界。

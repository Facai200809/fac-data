# 步骤 06：app 层 IPC command 与注册

> 文件：`src-tauri/src/app/mod.rs`（扩展，或拆 `app/chat_commands.rs` 视体量）、`src-tauri/src/lib.rs`（invoke_handler 注册）
> 依赖：[步骤 05](./05-store-service.md)

---

## 目标

按设计文档 §6 IPC 草案暴露本期所需的 command：项目 CRUD、会话 CRUD、消息分页与追加；`project_create` 承担 workspace 校验与 `.facadata/outputs/` 初始化。app 层只做转发、校验与 DTO 转换，无业务逻辑。

---

## 模块结构

```
src-tauri/src/app/
└── mod.rs   ← 所有 #[tauri::command] 定义 + pub fn 命令清单（供 lib.rs 注册）
```

---

## 核心定义

```rust
use tauri::State;
use crate::store::db::Db;
use crate::shared::{dto::chat as dto, error::AppError};

type CmdResult<T> = Result<T, AppError>;   // AppError 已 Serialize，可直接作为 command Err

// ---- 项目 ----

/// 项目列表
#[tauri::command]
pub async fn project_list(db: State<'_, Db>) -> CmdResult<Vec<dto::ProjectDto>> { /* 调 service::project::list */ }

/// 创建项目：先校验 path 存在（fs::metadata）→ shared::workspace::ensure_outputs_dir 建
/// `.facadata/outputs/` → 调 service::project::create 落库
#[tauri::command]
pub async fn project_create(db: State<'_, Db>, input: dto::CreateProjectInput) -> CmdResult<dto::ProjectDto> { /* ... */ }

/// 项目改名
#[tauri::command]
pub async fn project_update(db: State<'_, Db>, input: dto::UpdateProjectInput) -> CmdResult<dto::ProjectDto> { /* ... */ }

/// 删除项目（级联删除会话与消息）
#[tauri::command]
pub async fn project_delete(db: State<'_, Db>, id: String) -> CmdResult<()> { /* ... */ }

// ---- 会话 ----

#[tauri::command]
pub async fn conversation_list(db: State<'_, Db>, project_id: String) -> CmdResult<Vec<dto::ConversationDto>> { /* ... */ }

#[tauri::command]
pub async fn conversation_create(db: State<'_, Db>, input: dto::CreateConversationInput) -> CmdResult<dto::ConversationDto> { /* ... */ }

#[tauri::command]
pub async fn conversation_delete(db: State<'_, Db>, id: String) -> CmdResult<()> { /* ... */ }

// ---- 消息 ----

/// 分页拉取消息（conversation 变更时前端按 before_seq 游标向上翻页）
#[tauri::command]
pub async fn message_list(db: State<'_, Db>, input: dto::ListMessagesInput) -> CmdResult<Vec<dto::MessageDto>> { /* ... */ }

/// 追加一条用户消息并落库（assistant/tool 由 master loop 旁路写入，ADR-008 计划覆盖）
#[tauri::command]
pub async fn message_append(db: State<'_, Db>, input: dto::AppendMessageInput) -> CmdResult<dto::MessageDto> { /* ... */ }
```

### lib.rs invoke_handler 注册

```rust
tauri::Builder::default()
    .setup(|app| { /* 步骤 01：store::init + manage */ })
    .invoke_handler(tauri::generate_handler![
        app::project_list, app::project_create, app::project_update, app::project_delete,
        app::conversation_list, app::conversation_create, app::conversation_delete,
        app::message_list, app::message_append,
    ])
```

---

## 调用关系

```
前端 lib/chat.ts（步骤 07）──invoke──▶ app command（本步骤）
                                          │ State<Db> 取连接
                                          │ project_create 额外走 shared::workspace（目录初始化）
                                          ▼
                                      store::service（步骤 05）
```

---

## 设计要点

1. **workspace 副作用放 app 层**：`fs::metadata` 与 `ensure_outputs_dir` 是文件系统副作用，app 是唯一的编排层（store 不碰文件系统、shared 是纯函数叶子），`project_create` 按顺序"校验 → 建目录 → 落库"是标准 command 组装。
2. **本期 command 集合与设计文档 §6 的差异是裁剪而非冲突**：`conversation_update` / `agent_send` / `agent_cancel` 留待 ADR-008（无来源字段与未实现的循环不暴露空壳接口）；`message_append` 是用户确认新增（master loop 落地前用户消息落库的唯一入口）。
3. **State<'_, Db> 异步 command 约定**：Tauri 2 异步 command 持有 `State` 引用需 `'static` 借用（返回 `CmdResult` 已满足）；`Db` 是 `Arc` 克隆廉价，command 内直接 `&db.0` 传给 service。
4. **入参为结构体而非散参**：`ListMessagesInput` / `AppendMessageInput` 打包入参便于后续扩展（翻页游标、role 扩展）而不破坏前端调用签名。
5. **不做 command 层去重/缓存**：数据面单一（SQLite 直查），端侧量级下无性能压力；缓存属过度设计，留给真实瓶颈出现时再议。

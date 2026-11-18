# 步骤 05：store service 层——三层模型业务读写

> 文件：`src-tauri/src/store/service/mod.rs` + `project.rs` + `conversation.rs` + `message.rs`（均新建）、`src-tauri/src/store/mod.rs`（追加导出）
> 依赖：[步骤 02](./02-shared-dto.md)（DTO / AppError）、[步骤 04](./04-store-entities.md)（实体）

---

## 目标

在 store 模块内提供三层模型的全部读写函数（入参/出参均为 `shared::dto` 类型）：项目 CRUD（path 唯一性）、会话 CRUD、消息追加（seq 单调递增）与分页读取。这是 `app` 层唯一可调用的 store 面。

---

## 模块结构

```
src-tauri/src/store/service/
├── mod.rs            ← 门面：pub use 三个子模块
├── project.rs        ← 项目 CRUD
├── conversation.rs   ← 会话 CRUD
└── message.rs        ← 消息追加与分页
```

---

## 核心定义

### service/mod.rs（常量与约定归口）

```rust
/// conversation.status 取值
pub const CONVERSATION_ACTIVE: &str = "active";
pub const CONVERSATION_ARCHIVED: &str = "archived";
/// message.status 取值
pub const MESSAGE_COMPLETE: &str = "complete";
pub const MESSAGE_TRUNCATED: &str = "truncated";
/// 会话默认模型（genai resolver 形式，一期固定默认值，UI 不可改）
pub const DEFAULT_MODEL: &str = "deepseek:deepseek-chat";
```

### service/project.rs

```rust
use sea_orm::DatabaseConnection;
use crate::shared::dto::chat::{CreateProjectInput, ProjectDto, UpdateProjectInput};
use crate::shared::error::AppError;

/// 全量项目列表，按 created_at 升序
pub async fn list(db: &DatabaseConnection) -> Result<Vec<ProjectDto>, AppError> { /* ... */ }

/// 创建项目：校验 workspace 路径存在（fs::metadata）→ path 查重（重复返回 DuplicatePath）
/// → 生成 uuid id → 落库。
/// 注意：`.facadata/outputs` 目录创建不在本层（store 不碰文件系统），由 app 层调用 shared::workspace。
pub async fn create(db: &DatabaseConnection, input: CreateProjectInput) -> Result<ProjectDto, AppError> { /* ... */ }

/// 改名（仅 name；path 与 workspace 绑定不可改——改 path 意味着换项目）
pub async fn update(db: &DatabaseConnection, input: UpdateProjectInput) -> Result<ProjectDto, AppError> { /* ... */ }

/// 删除项目（conversation/message 靠数据库级联清理）
pub async fn delete(db: &DatabaseConnection, id: &str) -> Result<(), AppError> { /* ... */ }
```

### service/conversation.rs

```rust
/// 指定项目下会话列表，按 updated_at 倒序
pub async fn list_by_project(db: &DatabaseConnection, project_id: &str) -> Result<Vec<ConversationDto>, AppError> { /* ... */ }

/// 创建会话：校验 project 存在（不存在返回 NotFound）→ title 兜底"新对话"→ model/status 写默认值
pub async fn create(db: &DatabaseConnection, input: CreateConversationInput) -> Result<ConversationDto, AppError> { /* ... */ }

/// 删除会话（message 级联清理）
pub async fn delete(db: &DatabaseConnection, id: &str) -> Result<(), AppError> { /* ... */ }
```

### service/message.rs

```rust
/// 追加一条用户消息（一期 IPC 唯一写入口；assistant/tool/summary 由后续 master loop 旁路写入）：
/// 1) 事务内查询当前会话 max(seq)
/// 2) seq = max + 1（空会话从 1 开始），id = uuid v4，role = "user"，
///    tool_calls / tool_call_id = None，status = complete，created_at = now
/// 3) 插入 message + 更新 conversation.updated_at，同一事务提交
pub async fn append_user_message(db: &DatabaseConnection, conversation_id: &str, content: &str) -> Result<MessageDto, AppError> { /* ... */ }

/// 分页读取：按 seq 降序取 limit 条，再反转为升序返回；
/// before_seq = None 时从最新开始。conversation 不存在返回 NotFound。
pub async fn list_page(db: &DatabaseConnection, input: ListMessagesInput) -> Result<Vec<MessageDto>, AppError> { /* ... */ }

/// 实体 → DTO 转换（模块私有，tool_calls: Option<Json> → Option<Value> 直通）
fn to_dto(m: entity::message::Model) -> MessageDto { /* ... */ }
```

### store/mod.rs 导出面

```rust
pub mod db;
pub mod entities;   // pub 导出供本模块 service 与未来 agent（ADR-008）使用，service 是对外唯一业务面
pub mod migration;
pub mod service;
```

---

## 调用关系

```
06 app command（tauri::State<Db>）
        │
        ▼
store::service::{project, conversation, message}   ← 唯一对外业务面，出入参均为 shared::dto
        │  sea_orm API（find / insert / delete / Transaction）
        ▼
04 entities ──▶ SQLite（03 migration 表结构）
```

---

## 设计要点

1. **seq 在事务内 max+1**：端侧单用户、同会话写入天然串行（发送是逐条交互），事务 + 联合唯一索引兜底已足够，无需引入计数器表或雪花 id 等复杂机制。
2. **path 唯一性先查再插**：直接靠 unique 约束报错会拿到 DbErr 原文，先查一次才能返回语义化的 `AppError::DuplicatePath`（前端可提示"该项目路径已存在"）。
3. **路径存在性校验在 store 还是 app？——拆开**：`create` 里只做"非空字符串"级别校验，`fs::metadata` 与目录创建由 app 层（步骤 06）先行调用 `shared::workspace` 完成。store 保持"只管库"的边界（红线 §2 的精神：store 不引入文件系统副作用）。
4. **列表排序约定固定**：项目按 created_at 升序（树形菜单稳定）、会话按 updated_at 倒序（最近活跃在前）、消息按 seq 升序——前端无需二次排序，契约由本层固化。
5. **update 仅开放 name**：`model` / `status` 的变更入口属于后续 agent 场景（ADR-008 会话恢复、归档），本期不暴露可写字段，避免无来源的状态机。

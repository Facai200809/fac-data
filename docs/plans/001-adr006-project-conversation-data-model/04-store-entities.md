# 步骤 04：store 实体定义（project / conversation / message）

> 文件：`src-tauri/src/store/entities/mod.rs` + `project.rs` + `conversation.rs` + `message.rs`（均新建）、`src-tauri/src/store/mod.rs`（追加导出）
> 依赖：[步骤 03](./03-store-migration.md)（表结构）

---

## 目标

定义三个 SeaORM 实体（Model / ActiveModel / Entity / Relation），与 migration 表结构一一对应。实体类型不出 `store` 边界，对外只通过步骤 05 的 service 暴露 DTO。

---

## 模块结构

```
src-tauri/src/store/entities/
├── mod.rs            ← pub use 三个实体
├── project.rs
├── conversation.rs
└── message.rs
```

---

## 核心定义

### entities/project.rs

```rust
use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "project")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    pub name: String,
    pub path: String,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(has_many = "super::conversation::Entity")]
    Conversation,
}

impl Related<super::conversation::Entity> for Entity { /* conversation via project_id */ }

impl ActiveModelBehavior for ActiveModel {}
```

### entities/conversation.rs

```rust
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "conversation")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub model: String,
    pub status: String,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(belongs_to = "super::project::Entity", from = "Column::ProjectId", to = "super::project::Column::Id")]
    Project,
    #[sea_orm(has_many = "super::message::Entity")]
    Message,
}
```

### entities/message.rs

```rust
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "message")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    pub conversation_id: String,
    pub seq: i64,
    pub role: String,
    pub content: String,
    /// json 列：sea-orm with-json 特性下映射 serde_json::Value
    pub tool_calls: Option<Json>,
    pub tool_call_id: Option<String>,
    pub status: String,
    pub compacted_upto_seq: Option<i64>,
    pub created_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(belongs_to = "super::conversation::Entity", from = "Column::ConversationId", to = "super::conversation::Column::Id")]
    Conversation,
}
```

### entities/mod.rs

```rust
pub mod conversation;
pub mod message;
pub mod project;
```

---

## 调用关系

```
05 service ──▶ Entity::find() / insert(active_model) / delete()
                  │
                  ▼
              实体 Model（本步骤交付）──映射──▶ migration 表结构（步骤 03）
                  │
                  ▼ （service 层转换，实体不出 store）
              shared::dto::chat::*Dto
```

---

## 设计要点

1. **实体字段与 migration 逐列对齐**：编码阶段以本文件 + 步骤 03 为准做一次对照即可，无需再查设计文档。
2. **Relation 只声明必须的 belongs_to / has_many**：级联删除靠数据库 `ON DELETE CASCADE`（步骤 03），实体的 Relation 仅供将来 join 查询使用，不引入多余关联。
3. **`status` / `role` 用 String 列**：与设计文档 §3.1 一致；状态枚举的语义约束由 shared 常量（步骤 05 service 定义 `ROLE_USER` 等）+ IPC 入参限制保证，不引入 sea-orm ActiveEnum 增加转换层。
4. **`tool_calls` 用 `Option<Json>`**：sea-orm `with-json` 下 `Json` 即 `serde_json::Value`，与 DTO 字段直通转换。

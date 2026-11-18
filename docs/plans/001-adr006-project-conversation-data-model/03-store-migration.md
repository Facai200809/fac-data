# 步骤 03：SeaORM migration——三张表建表

> 文件：`src-tauri/src/store/migration/mod.rs` + `src-tauri/src/store/migration/m0001_init.rs`（均新建）、`src-tauri/src/store/mod.rs`（追加导出）
> 依赖：[步骤 01](./01-deps-db.md)（migration 在 `store::init` 中执行）

---

## 目标

以 SeaORM migration 建立 `project` / `conversation` / `message` 三张表。这是全项目唯一的 DDL 入口（红线 §6），表结构对齐设计文档 §3.1。

---

## 模块结构

```
src-tauri/src/store/migration/
├── mod.rs          ← Migrator 聚合（seaorm_migrations!）
└── m0001_init.rs   ← 首个迁移：三张表
```

---

## 核心定义

### migration/mod.rs

```rust
pub struct Migrator;

// sea-orm 提供的宏：聚合迁移列表 + 维护 seaql_migrations 版本表
#[async_trait::async_trait]
impl sea_orm_migration::MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn sea_orm_migration::MigrationTrait>> {
        vec![Box::new(m0001_init::Migration)]
    }
}
```

### migration/m0001_init.rs（表结构伪代码，字段名 snake_case 列名）

```rust
// 三张表均为 uuid 文本主键，由应用层生成（service 层 new），不用自增主键——
// id 是跨端 DTO 身份，与 IPC/前端直接对应。
//
// project：
//   id           text  PK
//   name         text  not null
//   path         text  not null unique     ← workspace 路径唯一性（service 层先查再插给出语义化错误）
//   created_at   timestamp  not null
//   updated_at   timestamp  not null
//
// conversation：
//   id           text  PK
//   project_id   text  not null → project.id ON DELETE CASCADE
//   title        text  not null
//   model        text  not null            ← 一期默认 "deepseek:deepseek-chat"（service 层写入默认值）
//   status       text  not null default 'active'
//   created_at   timestamp  not null
//   updated_at   timestamp  not null
//
// message：
//   id                text  PK
//   conversation_id   text  not null → conversation.id ON DELETE CASCADE
//   seq               i64   not null        ← 会话内单调递增，唯一性由 (conversation_id, seq) 联合唯一索引保证
//   role              text  not null        ← system | user | assistant | tool | summary
//   content           text  not null        ← 允许空串（纯 tool_calls 消息）
//   tool_calls        json  null            ← serde_json::Value
//   tool_call_id      text  null
//   status            text  not null default 'complete'
//   compacted_upto_seq i64  null            ← ADR-009 检查点预留
//   created_at        timestamp not null
//   + UNIQUE INDEX (conversation_id, seq)

pub struct Migration;

#[async_trait::async_trait]
impl sea_orm_migration::MigrationTrait for Migration {
    // 用 sea_query 的 Table::create_statement / Index::create 声明式构建，
    // 禁止手写 SQL DDL 字符串（红线 §6 的检测对象是字面量）
    async fn up(&self, manager: &SchemaManager<'_>) -> Result<(), DbErr> { /* 三张表 + 联合唯一索引 */ }
    async fn down(&self, manager: &SchemaManager<'_>) -> Result<(), DbErr> { /* 逆序 drop */ }
}
```

---

## 调用关系

```
store::init（步骤 01）
   └─▶ Migrator::up(&conn, None)   ← 启动时执行全部未应用迁移
            └─▶ m0001_init.up      ← 本步骤交付
```

---

## 设计要点

1. **DDL 只存在于 migration 目录**：`sea_query` 声明式构建不产生 SQL 字面量，天然满足红线 §6 的静态检测；`down` 必须实现（端侧升级可回溯）。
2. **级联删除在数据库层完成**：`ON DELETE CASCADE` 让 `project_delete` / `conversation_delete` 一条删除语句即可清理子孙数据，service 层不再手写循环删除（消息量大时逐条删是性能坑）。
3. **(conversation_id, seq) 联合唯一索引**：seq 单调递增是会话回放与 `before_seq` 分页的秩序保证；数据库层兜底重复写入，service 层的 max+1 分配在事务内执行（步骤 05）。
4. **id 用应用层 uuid 而非自增**：id 直接进 DTO 与前端，自增主键会暴露内部计数且双库演进（未来 workspace 内嵌库）时跨库冲突；uuid 文本主键与设计文档 §3.1 一致。
5. **时间列用 timestamp**：chrono `DateTime<Utc>` 在 sea-orm `with-chrono` 特性下直接映射，无需手写转换。

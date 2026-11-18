# 计划 001：Project/Conversation/Message 数据模型与持久化（ADR-006）

> 决策依据：`decisions/006-project-conversation-data-model.md`
> 设计依据：`docs/design/ai-foundation.md` §2.2（store 结构）、§3.1（数据结构）、§5（workspace 约定）、§6（IPC 草案）

## 目标

按 ADR-006 落地三层会话模型：`store` 模块引入 SeaORM + SQLite，新建 `project` / `conversation` / `message` 三张表（migration 唯一入口），提供 service 层 CRUD；`app` 层暴露项目/会话/消息 IPC command（含 `project_create` 的 workspace 目录初始化与 `message_append` 用户消息落库）；前端 `chat store` 从 mock 切换到真实 IPC。

**范围边界**：本计划不实现 master loop（ADR-008）、工具体系（ADR-007）、上下文压缩（ADR-009）——`Message` 表保留 `tool_calls` / `compacted_upto_seq` 等字段为其预留，但不含写入来源；assistant 回复前端仍为占位。

**验证命令**：

```bash
cargo check --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml --lib
npm run build && npm test
python .agents/skills/facai-selfcheck/scripts/selfcheck.py
```

## 架构总览

```
src-tauri/src/
├── shared/
│   ├── mod.rs            ← 追加导出 dto、error、workspace 子模块
│   ├── error.rs          ← [新] AppError 公共错误枚举（thiserror + Serialize）
│   ├── dto/chat.rs       ← [新] ProjectDto / ConversationDto / MessageDto 与 IPC 入参
│   └── workspace.rs      ← [新] workspace 目录约定路径（.facadata/outputs）与目录创建
├── store/
│   ├── mod.rs            ← 扩展：模块门面 + init() 连接初始化 + Db 托管类型
│   ├── db.rs             ← [新] DatabaseConnection 创建（app data dir 下 SQLite）+ 启动迁移
│   ├── migration/
│   │   ├── mod.rs        ← [新] Migrator Trait 聚合
│   │   └── m0001_init.rs ← [新] 三张表建表 DDL（唯一 DDL 入口，红线 §6）
│   ├── entities/
│   │   ├── mod.rs        ← [新] 实体导出
│   │   ├── project.rs    ← [新] Project 实体
│   │   ├── conversation.rs ← [新] Conversation 实体
│   │   └── message.rs    ← [新] Message 实体
│   └── service/
│       ├── mod.rs        ← [新] service 门面
│       ├── project.rs    ← [新] 项目 CRUD（path 唯一性校验）
│       ├── conversation.rs ← [新] 会话 CRUD
│       └── message.rs    ← [新] 消息追加（seq 单调递增）与分页读取
├── app/
│   └── mod.rs            ← 扩展：project_* / conversation_* / message_* IPC command + 注册
└── lib.rs                ← 扩展：setup 中初始化数据库并 manage，invoke_handler 注册

src/
├── types/chat.ts         ← [新] Rust DTO 的 TS 镜像（camelCase）
├── lib/chat.ts           ← [新] 会话域 IPC 封装（归口层）
├── stores/chat.ts        ← 改造：删除 mock，action 内部改为 IPC 调用（对外签名不变）
└── pages/chat.tsx        ← 微调：适配异步化后的 store action
```

## 步骤索引

| 步骤 | 文件 | 内容摘要 | 依赖 |
|------|------|----------|------|
| 01 | [01-deps-db.md](./01-deps-db.md) | Cargo 依赖引入 + store 数据库连接管理与启动迁移 | 无 |
| 02 | [02-shared-dto.md](./02-shared-dto.md) | shared 公共错误 + 三层模型 DTO + workspace 约定工具 | 无（与 01 可并行） |
| 03 | [03-store-migration.md](./03-store-migration.md) | SeaORM migration：三张表建表 | 01 |
| 04 | [04-store-entities.md](./04-store-entities.md) | 三个 SeaORM 实体定义 | 03 |
| 05 | [05-store-service.md](./05-store-service.md) | store service 层：CRUD、seq 分配、级联删除、path 去重 | 02, 04 |
| 06 | [06-app-commands.md](./06-app-commands.md) | app 层 IPC command + lib.rs 注册 + workspace 初始化接线 | 05 |
| 07 | [07-frontend-wiring.md](./07-frontend-wiring.md) | 前端 types 镜像 + lib 封装 + chat store 替换 mock | 06 |
| 08 | [08-contract-acceptance.md](./08-contract-acceptance.md) | 契约登记（spec/store-contract.md）+ 全量验收 | 07 |

## 依赖关系图

```
01 依赖引入 + db ──┐
                   ├──▶ 03 migration ──▶ 04 entities ──┐
02 shared DTO ─────┤（DTO 与 db 无依赖，01/02 可并行）   ├──▶ 05 service ──▶ 06 app IPC ──▶ 07 前端接线 ──▶ 08 契约+验收
                   └───────────────────────────────────┘
```

## 约定（继承 coding-rule.md）

- **依赖方向**：`store` / `shared` 只依赖自身与 shared（`store → shared`）；`app` 可依赖全部。service 函数签名入参/出参使用 `shared::dto` 类型，实体类型不出 `store` 边界。
- **错误处理**：统一 `shared::error::AppError`（thiserror），`?` 传播；业务代码禁 `unwrap` / `println!`；日志用 `tracing`。
- **DDL 红线**：建表只允许出现在 `store/migration/`；其余任何位置禁 SQL 字面量，查询一律走 SeaORM API。
- **序列化**：Rust DTO 统一 `#[serde(rename_all = "camelCase")]`，前端 TS 字段名与其保持一致。
- **IPC 归口**：前端只有 `src/lib/chat.ts` 调 `invoke`；stores / components 只 import lib 函数。
- **注释**：公开 API 中文文档注释（Rust `///`、TS JSDoc）。
- **测试归口**：Rust 实体内联 `#[cfg(test)]`；前端 vitest 与被测文件同目录。

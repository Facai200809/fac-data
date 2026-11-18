# spec/store-contract.md — store 自有数据持久化行为契约

> 源码映射：`src-tauri/src/store/`（见 pipeline.config.yaml `spec_mapping`）
> 本模块行为变更时，须同步更新本文件（/facai-contract）。

## 行为契约清单

| 标识符 | 描述 |
|-------|------|
| `store.persistence` | ORM + SQLite，仅持久化项目自有数据（用户配置、习惯、会话记录）；禁止写入用户分析数据 |
| `store.migration` | 建表/表结构变更唯一入口为 `store/migration/`（红线 §6），随应用启动自动执行（`store::init`），任何 command 不触发 DDL |
| `store.db` | SQLite 库文件位于 Tauri app data 目录（`facadata.sqlite3`）；连接经 `Db(Arc<DatabaseConnection>)` 以 Tauri Managed State 注入，路径含空格等字符时做百分号编码 |
| `store.service.project` | 项目 CRUD：path 全局唯一（重复返回 DuplicatePath）；name 为空时取 path 末级目录名兜底；仅开放 name 修改（path 不可改）；删除经数据库级联清理会话与消息；列表按 created_at 升序；实体不出 store 边界，对外仅 shared DTO |
| `store.service.conversation` | 会话 CRUD：创建校验项目存在（不存在返回 NotFound），model 默认 `deepseek:deepseek-chat`、status 默认 `active`、title 兜底"新对话"；列表按 updated_at 倒序 |
| `store.service.message` | 消息追加：seq 会话内单调递增（事务内倒序取最大 seq + 1，(conversation_id, seq) 联合唯一索引兜底），追加同时更新会话 updated_at；一期 role 固定 user；分页按 before_seq 游标、升序返回（默认 100 条，上限 500）；conversation 不存在返回 NotFound |
| `app.chat_commands` | IPC command 集合：project_list/create/update/delete、conversation_list/create/delete、message_list、message_append；project_create 负责校验 workspace 路径存在（绝对路径 + 目录）并初始化 `.facadata/outputs/`；错误统一序列化为 `{code, message}`（AppError） |

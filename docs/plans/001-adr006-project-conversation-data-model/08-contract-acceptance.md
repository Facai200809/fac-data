# 步骤 08：契约登记与全量验收

> 文件：`spec/store-contract.md`（登记）、`docs/plans/001-.../`（本计划收尾）
> 依赖：[步骤 07](./07-frontend-wiring.md)

---

## 目标

将本期落地的行为登记进 `spec/` 契约（`/facai-selfcheck` 的契约同步检查依据），并执行全量验收命令确认整计划跑通。

---

## 模块结构

```
spec/
└── store-contract.md   ← 登记：三层会话模型持久化行为
```

---

## 契约登记内容（store-contract.md 追加）

| 标识符 | 描述 |
|-------|------|
| `store.service.project` | 项目 CRUD：path 全局唯一（重复返回 DuplicatePath）；删除经数据库级联清理会话与消息；实体不出 store 边界，对外仅 shared DTO |
| `store.service.conversation` | 会话 CRUD：创建校验项目存在，model/status 默认值（DEFAULT_MODEL / active）；列表按 updated_at 倒序 |
| `store.service.message` | 消息追加：seq 会话内单调递增（事务内 max+1 + (conversation_id, seq) 唯一索引兜底），追加同时更新会话 updated_at；分页按 before_seq 游标、升序返回 |
| `store.migration` | 建表/表结构变更唯一入口为 store/migration（红线 §6），启动时自动执行 |
| `app.chat_commands` | IPC command 集合：project_list/create/update/delete、conversation_list/create/delete、message_list、message_append；project_create 负责校验 workspace 路径存在并初始化 `.facadata/outputs/` |

> 登记后运行 `/facai-contract` 语义核对一遍，确认与 spec/ 现有条目无冲突。

---

## 验收清单（全部通过即计划完成）

```bash
# 1. 编译与静态检查
cargo check --manifest-path src-tauri/Cargo.toml

# 2. Rust 测试（service 层 CRUD / seq 递增 / path 去重用内存 SQLite 覆盖）
cargo test --manifest-path src-tauri/Cargo.toml --lib

# 3. 前端构建与测试
npm run build
npm test

# 4. 提交前自检（依赖红线 + IPC 归口 + 契约同步）
python .agents/skills/facai-selfcheck/scripts/selfcheck.py
```

### 人工冒烟（tauri dev）

1. 新建项目：选择本地文件夹 → 树上出现项目节点，文件夹内生成 `.facadata/outputs/`；
2. 重复选择同一文件夹建项目 → 提示"路径已存在"；
3. 创建会话 → 树上出现会话节点；发送消息 → 重启应用后消息仍在（持久化生效）；
4. 删除项目 → 其下会话与消息一并消失；重启后仍消失。

---

## 设计要点

1. **契约先行于提交**：`selfcheck` 会对比代码与 `spec/` 同步状态，先登记再跑自检可一次通过，避免 WARN 往返。
2. **测试归口**：Rust 用内联 `#[cfg(test)]`（sea-orm 内存 SQLite：`Database::connect("sqlite::memory:")` + 临时跑 migration），前端 vitest 同目录——覆盖 seq 递增、path 去重、级联删除、分页游标四个核心行为即可，不做 UI 快照测试（本期 UI 无逻辑变更）。

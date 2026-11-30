# 步骤 10：契约同步与全量验收

> 文件：`spec/data-contract.md`（更新）、`spec/store-contract.md`（更新）、`spec/agent-contract.md`（更新）
> 依赖：全部前置步骤

---

## 目标

行为契约与 ADR-011 对齐（data 链路重构是契约级变更），随后跑全量自检确认依赖红线/编译/测试全部通过。

---

## 模块结构

```
spec/
├── data-contract.md    ← 重构契约：扫描制 → 注册制（本步骤核心）
├── store-contract.md   ← 追加 conf_kv 表与盐机制
└── agent-contract.md   ← 数据工具面 4 工具定义更新
```

---

## 契约更新要点

**data-contract.md（重构）**：

- 数据源定义：workspace 文件扫描 → `.fac/manifest.json` 注册制（TableEntry/ConnectionEntry/ScriptEntry）
- 查询模型：Filter/OrderBy/QueryPlan 内存查询 → DuckDB SQL（只读网关 + LIMIT 注入）
- 三 schema 写权限：origin 只读 / derived 可写 / metrics 指标（物理连接级）
- 导入管道：格式矩阵（xlsx/csv/json 原生、xls calamine 兜底）、ImportMode 语义、表名归一化规则
- .fac 目录契约与原子写语义
- 删除旧契约中的 scan_workspace / preview / QueryPlan 条目

**store-contract.md（追加）**：conf_kv 表定位（单行零散配置）、盐机制（seed 生成、get_or_create 幂等、永不轮换覆盖）。

**agent-contract.md（更新）**：数据工具组定义替换为 list_datasources / inspect_schema / sql_query / import_data（入参 schema、错误语义：未知列/写语句拒绝/workspace 外导入拒绝），系统提示词 manifest 摘要注入行为。

---

## 验收流程

1. `cargo check --manifest-path src-tauri/Cargo.toml` —— 编译
2. `cargo test --manifest-path src-tauri/Cargo.toml --lib` —— 后端测试（含旧 query.rs 测试删除后的全绿）
3. `npm run build && npm test` —— 前端构建与测试
4. `python .agents/skills/facai-selfcheck/scripts/selfcheck.py` —— 红线自检：
   - 依赖方向：data 不 import store/agent；shared 零反向依赖
   - 硬编码 SQL：源码无业务 SQL 字面量（导入语句运行时拼装属例外二）
   - 密钥不落源码：connections.rs / fac.rs 无明文密码字面量
   - IPC 归口：前端仅 lib/data.ts 出现 invoke
5. 端到端手测（真机）：新建项目 → fac_open → 前端导入 xlsx → 表预览 → chat 问数（agent 走 sql_query）→ 删表。
6. 旧数据兼容确认：含 `.facadata` 的旧 workspace 打开不报错（目录被忽略，引导重新导入）。

---

## 设计要点

1. 契约先行于提交：spec 与代码同 PR 同步，selfcheck 的契约检查项 WARN 须清零。
2. 本步骤是发布门禁：全绿才允许 facai-coding 收尾提交。

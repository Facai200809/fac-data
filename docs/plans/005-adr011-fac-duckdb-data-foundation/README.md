# 计划 005：.fac 数据基建与 DuckDB 单一事实源（ADR-011）

> 决策依据：`decisions/011-fac-duckdb-data-foundation.md`；方案正文：`docs/design/data-foundation.md`

## 目标

把用户分析数据链路从"workspace 扫描发现 + 内存结构化查询"升级为"`.fac/` 目录契约 + DuckDB 单一事实源 + manifest 注册制"，agent 数据工具切换为 SQL 表达，前端数据导入/表浏览落地。

验证命令：`cargo test --manifest-path src-tauri/Cargo.toml --lib && npm run build && python .agents/skills/facai-selfcheck/scripts/selfcheck.py`

## 架构总览

```
src-tauri/src/
├── shared/crypto.rs              ← 通用加密模块（HKDF + AES-256-GCM，叶子）
├── store/
│   ├── entities/conf_kv.rs       ← conf_kv 实体（单行零散配置）
│   ├── migration/m0006_conf_kv.rs← conf_kv 建表 + seed 盐
│   └── service/conf_kv.rs        ← get/set + get_or_create_salt
├── data/
│   ├── fac.rs                    ← .fac 骨架/路径/fac.json/manifest 读写（新增）
│   ├── warehouse.rs              ← DuckDB 实例 + 写 actor + 只读连接网关（新增）
│   ├── import.rs                 ← 导入管道（xlsx/csv/json 原生，xls calamine 兜底）（新增）
│   ├── connections.rs            ← connections.json 加密凭证注册表（新增）
│   ├── datasource.rs             ← 扫描制废止：仅保留 resolve 供 origin 文件校验（改造）
│   ├── reader.rs                 ← 收敛为 xls 兜底解析器（改造）
│   ├── query.rs                  ← 废止删除（SQL 取代）
│   └── schema.rs                 ← 保留（xls 兜底与 manifest 列推断共用）
├── agent/tools/data_tools.rs     ← 4 工具重写：list_datasources/inspect_schema/sql_query/import_data（改造）
└── app/datasource.rs             ← 数据源管理 IPC commands（新增）

src/
├── lib/data.ts                   ← IPC 归口封装（新增）
├── types/data.ts                 ← DTO 镜像（新增）
└── pages/data/
    ├── import.tsx                ← 数据导入页实做（改造）
    ├── tables.tsx                ← 表浏览/预览页（新增）
    └── connections.tsx           ← 连接注册 CRUD（外部库导入仍 defer）（改造）
```

## 步骤索引

| 步骤 | 文件 | 内容摘要 | 依赖 |
|------|------|---------|------|
| 01 | [01-shared-crypto.md](./01-shared-crypto.md) | shared 通用加密模块 | 无 |
| 02 | [02-store-conf-kv.md](./02-store-conf-kv.md) | conf_kv 表 + migration seed 盐 | 无（可并行） |
| 03 | [03-data-fac.md](./03-data-fac.md) | .fac 骨架 + fac.json + manifest 读写 | 无（可并行） |
| 04 | [04-data-warehouse.md](./04-data-warehouse.md) | DuckDB 实例 + 写 actor + 读网关 | 03 |
| 05 | [05-data-import.md](./05-data-import.md) | 导入管道 + manifest 登记 | 03, 04 |
| 06 | [06-data-connections.md](./06-data-connections.md) | 加密凭证注册表 | 01, 03 |
| 07 | [07-agent-tools.md](./07-agent-tools.md) | agent 数据工具重写 | 04, 05 |
| 08 | [08-app-commands.md](./08-app-commands.md) | IPC commands + FacManager 状态 | 02, 04, 05, 06 |
| 09 | [09-frontend.md](./09-frontend.md) | lib/types/三个数据页 | 08 |
| 10 | [10-contract-acceptance.md](./10-contract-acceptance.md) | 契约同步 + 全量验收 | 全部 |

## 依赖关系图

```
01 shared-crypto ──────┐
02 store-conf-kv ──────┼──▶ 08 app-commands ──▶ 09 frontend ──┐
03 data-fac ─▶ 04 warehouse ─▶ 05 import ─▶ 07 agent-tools │
   │              │            └──────────▶ 08             │
   └─▶ 06 connections ─────────────────────▶ 08             ▼
                                                 10 contract-acceptance ◀─ 全部
（01 / 02 / 03 三步可并行开工）
```

## 约定

- 依赖方向按 `ARCHITECTURE.md` 白名单；本计划涉及的关键流向：app 编排 store(盐) ↔ data(凭证文件)，data 只依赖 shared
- 错误统一 `shared/error.rs` 的 `AppError`；日志 `tracing`；禁 unwrap/println
- IPC DTO 定义在 `shared/dto/`，serde `rename_all = "camelCase"`；前端 `types/data.ts` 镜像
- 导入/COPY/建表语句由 manifest 元数据运行时拼装（domain-extra-rule §5 例外二），业务 SQL 禁止出现在源码
- 公开 API 中文文档注释；测试 Rust 内联 `#[cfg(test)]`，前端 vitest 同目录

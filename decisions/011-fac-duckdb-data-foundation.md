# ADR-011: .fac 数据基建与 DuckDB 单一事实源

状态: Accepted | 日期: 2026-11-24
关联: Refines ADR-002 / ADR-006（部分取代，见修订记录）；方案正文见 `docs/design/data-foundation.md`

## 背景与问题

现状的用户分析数据链路（ADR-006 workspace + 扫描发现）在"AI 数据分析工具"定位下暴露四个瓶颈：

1. 数据源 = 文件扫描发现，无注册、无元数据（行数/列类型/血缘），重命名即断引用
2. 查询为纯内存结构化条件（Filter/OrderBy），无聚合、切片、透视——描述性统计的核心表达走不通
3. agent 每次工具调用全量重读文件，无缓存
4. 前端数据源管理页全部占位，用户只能手动往 workspace 丢文件

同时 AI 与数据的交互是盲的：模型只能靠工具往返逐个探查数据源。

## 决策

1. **DuckDB 为用户分析数据的单一事实源**：每个项目 `.fac/datasource.db` 文件库，应用是唯一写者（进程内写 actor 串行写 + 多连接并发读）。选型经社区吐槽反向核查（单写者/OOM/内存安全/Rust 集成），无否决级风险。
2. **`.fac` 目录为项目数据契约**，替换现有 `.facadata/`（扫描制无注册数据，迁移成本≈0）：`fac.json`（结构版本）/ `manifest.json`（数据源注册表）/ `datasource.db` / `origin/`（原始文件）/ `script/` / `rule/` / `render/`（后三者本期仅建目录）。
3. **三 schema 写权限模型**：db 内 `origin`（原始导入，只读）/ `derived`（查询产物与 ETL 中间表，可写）/ `metrics`（固定指标结果）。执行点是物理连接属性（只读连接），不是约定。
4. **manifest.json 为 AI 的目录页**：表/列/行数/血缘/脚本注册，系统提示词注入摘要，任何变更自动同步，启动时以 db 为准校正。
5. **凭证加密方案**：store 新增 conf_kv 表存密钥盐，shared 通用加密模块（HKDF-SHA256 派生 + AES-256-GCM），凭证密文落 `.fac/origin/connections.json`，启动解密入内存字典（data 连接注册表内部持有）；威胁边界为"防 .fac 单独泄露"，不防整机磁盘，OS Keychain 为将来演进项。
6. **SQL 红线口径澄清**：导入语句由 manifest 元数据运行时拼装，与 agent 动态生成 SQL 同一豁免精神；业务 SQL 仍禁止出现在源码。

## 备选方案对比

| 方案 | 说明 | 结果 |
|------|------|------|
| DuckDB 库（选定） | 嵌入式列存 OLAP，单一事实源 + SQL | ✅ 聚合/切片/透视全量 SQL 表达，社区活跃，官方路线图覆盖已知风险 |
| 维持扫描发现 + 内存查询 | 现状延续 | ❌ 无聚合能力、无元数据注册，描述性统计天花板锁死 |
| Apache DataFusion | Rust 原生查询引擎，内存安全 | ❌ 非终端产品：无事务/无存储引擎/无 catalog，需自建拼装，成本数月级 |
| SQLite 替代 | 稳定可靠（PyRIT 回退案例） | ❌ 无列存，OLAP 聚合能力不匹配；其适用场景是 OLTP |
| 凭证放 keychain | OS 级安全 | 缓：跨平台 keychain 适配成本高，本期加密落盘方案已覆盖主要泄露面，留作演进 |

## 理由

1. AI 出报表/看板的表达核心是 SQL 聚合，DuckDB 把 agent 能力从 Filter/OrderBy 抬到全 SQL；agent 动态生成 SQL 是模型最擅长的交互形态。
2. 社区吐槽集中在单写者与 OOM 两点：前者被"单进程桌面应用 + 写 actor"天然规避（Quack v2.0 2026 秋成熟后还可白得升级），后者用 `memory_limit` 50-60% + spilling 硬约束缓解——详见 design 文档 §5.1 证据表。
3. manifest 让 AI 一次调用获得全量数据目录，配合系统提示词摘要省掉整轮探查往返，是"AI 好交互"的支点。
4. 三 schema 约定守住"数据完全开放（读）但写可控"的信任底线，防止 AI 改坏原始数据。
5. `.fac` 契约目录让未来 rule/render DSL 有稳定挂载锚点（fac.json schemaVersion 留迁移钩子）。
6. `.fac` 除 db 外全文本可进 git；db 文件不进网盘同步（官方警告 file locks 不可靠）。

## 正面后果

- 描述性统计能力质变：聚合/切片/透视/窗口全部 SQL 化
- AI 数据交互成本骤降：manifest 摘要直出，无需盲扫
- 数据开放与安全并存：物理只读连接 + 三 schema，不靠提示词自觉
- origin 原始文件保留 + 注册制血缘，db 损坏可重导入

## 负面后果与缓解

- 跨进程锁冲突（用户外部工具打开 db）→ 唯一写者设计 + 可理解的锁冲突报错
- OOM 风险（部分操作绕过 buffer manager）→ memory_limit 50-60% 硬配置
- bundled C++ 编译慢 → CI sccache 缓存
- xls 旧格式 DuckDB 不支持 → calamine 兜底导入（经 Arrow 写入）
- 64MiB 上限作废 → 流式导入 + 可配置上限
- 盐与密文同机（混淆级保护）→ 威胁边界诚实声明，Keychain 演进项留档

## 修订记录

| 日期 | 变更 |
|------|------|
| 2026-11-24 | 初次建档（方案讨论稿 docs/design/data-foundation.md，经选型反向调研核查） |

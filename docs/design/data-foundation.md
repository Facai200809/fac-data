# 数据基建设计讨论稿 v0：.fac 目录 + DuckDB 数据源

> 状态：讨论稿（已过一轮用户拍板，待评审后转 ADR）
> 关联：ADR-006（workspace 落盘目录）、`spec/data`、`spec/store`

## 1. 背景与目标

现状：数据源 = workspace 文件扫描发现（无注册），查询为纯内存结构化条件（Filter/OrderBy），agent 4 个数据工具，前端数据页均为占位。

目标：以 **DuckDB 文件数据库为单一事实源**，以 **`.fac` 目录为项目数据契约**，让描述性统计（聚合/切片/透视）走 SQL，让 AI 通过 manifest + 少量高能力工具与数据交互，数据对 AI 完全开放（读），写权限收敛可控。

## 2. 已拍板决策

| 决策 | 结论 |
|------|------|
| 存储引擎 | DuckDB（嵌入式文件数据库），库文件 `.fac/datasource.db` |
| 项目数据目录 | 每个项目根目录固定 `.fac/`，替换现有 `.facadata/`（扫描制无注册数据，迁移成本≈0） |
| 表命名空间 | 三 schema 约束：`origin`（原始导入，只读）/ `derived`（查询产物、ETL 中间表，可写）/ `metrics`（固定指标结果，脚本可写） |
| 外部库导入（MySQL/PG/SQLite） | 本期 defer；凭证方案本期先落地 |
| 凭证存储 | 凭证文件放 `.fac/origin/`，内容经应用侧加密后落盘（方案见 §6） |

## 3. `.fac` 目录结构 v0

```
.fac/
├── fac.json            # 目录结构版本（schemaVersion）+ 项目级配置
├── manifest.json       # 数据源/表/脚本注册表（AI 的目录页，见 §4）
├── datasource.db       # DuckDB 主库（origin/derived/metrics 三 schema）
├── origin/             # 原始数据文件 + connections.json（加密凭证）
├── script/             # SQL-first 数据处理/指标脚本，头部声明 IO
├── rule/               # 脚本触发规则、指标计算规则（本期仅建目录）
└── render/             # 前端看板渲染规则（本期仅建目录）
```

约定：
- `datasource.db` 建议用户 `.gitignore`（二进制大文件 + 网盘边写边同步是损坏源）；`origin/scripts/rules/render` 为文本，鼓励进 git。
- 应用是 db 的唯一写者（进程内写队列）；用户用外部工具打开 db 时，应用需给出可理解的锁冲突报错。
- 扫描制数据源列表废止：`list_datasources` 改读 manifest。

## 4. manifest.json 设计

AI 交互的核心：一个工具调用拿到全部表/列/行数/血缘，避免盲扫；系统提示词注入 manifest 摘要，省掉一轮工具往返。

```jsonc
{
  "schemaVersion": 1,
  "tables": [{
    "name": "sales_2026",              // db 内表名（origin schema 下）
    "schema": "origin",
    "columns": [{ "name": "amount", "type": "DOUBLE" }],
    "rowCount": 128394,
    "origin": { "type": "file", "path": "origin/sales_2026.xlsx", "sheet": 1 },
    "importedAt": "2026-11-24T10:00:00+08:00",
    "importMode": "replace"            // replace | append
  }],
  "connections": [{ "id": "conn_1", "kind": "postgres", "host": "...", "port": 5432, "database": "..." }],
  "scripts": [{ "name": "dau.sql", "io": { "reads": ["origin.sales_2026"], "writes": ["metrics.dau"] } }]
}
```

- 管理原则：任何导入/删表/建连接/跑脚本操作后自动同步 manifest；manifest 与 db 的差异以 db 为准、启动时校正。
- `fac.json.schemaVersion` 为将来目录结构迁移留钩子。

## 5. 导入管道

- 文件导入：xlsx/csv/json 走 DuckDB 原生 reader（`COPY`/relational API）；**旧版 .xls DuckDB 不支持，保留 calamine 兜底**，解析后经 Arrow 写入。
- 现有 64MiB 上限作废，改为流式导入 + 可配置上限。
- 表命名：文件 stem 归一化为表名，冲突按 `importMode`（replace/append）处理，默认 replace。
- 写并发：单个 `Database` 实例 + 写入 actor（mpsc 队列串行写）+ 多连接并发读。DuckDB 跨进程为单写者模型，"写排队"在我们进程内实现。
- SQL 红线口径澄清（需 ADR）：导入语句由 manifest 元数据**运行时拼装**（与 agent 动态生成 SQL 同一豁免精神），业务 SQL 禁止出现在源码。

### 5.1 选型风险与缓解（社区吐槽核查结论）

| 吐槽（社区证据） | 官方回应 | 对本项目的影响 |
|------|------|------|
| 跨进程单写者（PyRIT 因此弃用改回 SQLite） | Quack 远程协议 v1.5.2 beta，v2.0（2026 秋）成熟；DuckLake v1.0 已生产级 | 单进程桌面应用 + 写 actor 已覆盖；v2.0 后可白得更好的多进程方案 |
| OOM（大 join / 十亿行数据，110+ issues；部分操作绕过 buffer manager） | 有专门 OOM 排障文档，支持 spilling to disk | `memory_limit` 设为系统内存 50-60%（桌面端低于官方默认 80%），`temp_directory` 固定到系统临时目录 |
| C++ 内存损坏（fuzzer 问题清单，HN 质疑） | 持续 fuzzing（OSS-Fuzz），不打算换语言 | 单机、无网络暴露面、数据源为用户自有文件，风险可控；不作为否决项 |
| Rust crate 曾社区维护滞后 + bundled C++ 编译慢 | 官方接管 rust client，v1.5.0 起版本号与内核对齐 | 编译耗时长仍是真的，CI 缓存 ccache/sccache |
| Excel 扩展仅支持 xlsx，xls 明确不支持 | 官方文档明确声明 | calamine 兜底方案维持（见上） |
| issue 3 个月不活跃自动关闭 | 无解（维护压力），非技术阻塞 | 接受 |

结论：吐槽属实且集中在我们已识别的单写者与 OOM 两点，官方均有明确路线图或文档级回应，无否决级风险。备选对照：DataFusion（Rust 原生内存安全）无事务/无存储引擎/需自行拼装 catalog 与扩展，开发成本远超收益；SQLite 无列存，聚合分析能力不匹配。DuckDB 维持最优解。
另：官方明确警告 file locks 在共享/网盘目录下不可靠——与 §3 的"db 不进网盘同步"约定互证。

## 6. 凭证加密方案

**流 向**（依赖方向红线：data 与 store 同层禁互依，编排放 app 层）：

```
app 层组装：store 读盐 → shared 加密模块 → data 写/读 .fac/origin/connections.json
```

- **conf_kv 表**：store 新增通用 KV 表存单行零散配置，migration seed 随机生成 32 位字符串作"密钥盐"（key: `credential_salt`）。
- **shared 加密模块**（shared 为叶子模块，仅依赖 RustCrypto crates）：
  - 密钥派生：`HKDF-SHA256(salt) → 32 字节密钥`（盐不直接当密钥用）
  - 加密算法：AES-256-GCM（认证加密，防篡改）
  - 密文格式：`base64(nonce ‖ ciphertext)`，每次加密随机 12 字节 nonce
- **落盘**：`connections.json` 中密码/凭证字段为密文，host/port/user/database 等非敏感参数明文（manifest 亦引用）。
- **运行时**：应用启动解密到内存字典；字典由 data 的连接注册表内部持有（interior mutability），不做全局静态散落。
- **盐轮换**：提供重加密例程；轮换盐时全量凭证重新加密，无凭证则直接重生成。
- **威胁边界（诚实声明）**：盐在应用数据目录、密文在项目目录，本方案防"`.fac` 被单独拷走/分享/进 git 时凭证泄露"；攻击者获得整机磁盘则两者皆得，属混淆级保护。升级路径（把盐挪入 OS Keychain）列为将来演进项，本期不做。

## 7. Agent 工具面（4 → 4，能力升级）

| 工具 | 变化 |
|------|------|
| `list_datasources` | 改读 manifest（表名/列/行数/血缘一次返回） |
| `inspect_schema` | 改查 DuckDB `DESCRIBE`（manifest 缓存为主，按需校准） |
| `preview_data` / `query_data` | **合并为 `sql_query`**：只读连接执行 SELECT，强制 LIMIT 注入；SQL 聚合/切片/透视取代 Filter/OrderBy 结构化查询 |
| `import_data`（新增） | 文件 → origin schema，登记 manifest |

写权限执行点：`sql_query` 走只读连接（`access_mode=read_only`），agent 对 origin 表物理不可写；derived/metrics 写入仅经 `run_script`/专用工具（本期 run_script 可缓）。

## 8. 架构影响

- **data 模块**：datasource.rs（扫描制）→ manifest + 导入管道 + DuckDB 网关（连接池/写 actor）；reader.rs 收敛为 xls 兜底与解析共享层；query.rs 结构化查询废止（SQL 取代）；analysis 模块保留（面向图表的描述性统计仍走 Rust 引擎）。
- **store 模块**：新增 conf_kv 表 + migration seed（盐）。
- **shared 模块**：新增通用加密模块。
- **app 模块**：数据源管理 IPC commands（导入/列表/删表/连接 CRUD），编排 store ↔ data。
- **前端**：数据导入页、表浏览/预览页落地；IPC 全部经 `src/lib/` 归口；`connections.tsx` 占位页本期保持（外部库 defer），连接注册能力随 manifest 先行。

## 9. 本期范围

**做**：.fac 骨架 + manifest v1 + DuckDB 集成（写 actor）+ 文件导入管道 + agent 工具切换 + conf_kv/加密模块/凭证文件 + 前端导入/表浏览页 + `.facadata` → `.fac` 替换。
**缓**：rule/render DSL、脚本执行引擎、外部库导入、live attach 模式、OS Keychain。

## 10. 待决问题

1. 脚本契约细节（SQL 头部声明格式、Python 沙箱对接）随 run_script 立项时定。
2. DuckDB 扩展离线预打包机制——随外部库导入一起做，本期文件导入不依赖扩展（xls 走 calamine）。
3. `sql_query` 是否放宽为允许写 derived/metrics（当前设计：写仅经脚本/专用工具）。

# spec/data-contract.md — data 数据接入行为契约

> 源码映射：`src-tauri/src/data/`（见 pipeline.config.yaml `spec_mapping`）
> 本模块行为变更时，须同步更新本文件（/facai-contract）。

## 行为契约清单

| 标识符 | 描述 |
|-------|------|
| （待实现后登记） | 用户分析数据（Excel/CSV/JSON/外部数据库）统一接入入口，不走 ORM |
| `data.scan.workspace` | 数据源发现 = 递归扫描 workspace，跳过 `.facadata/` 与隐藏条目，按 id（相对路径）字典序稳定输出；id 反解经防穿越校验 |
| `data.read.formats` | 支持 Excel（首 sheet 首行表头）/ CSV（首行表头 + 列级类型嗅探强转）/ JSON（顶层对象数组或 NDJSON）；单文件上限 64 MiB，超限报 DataFormat |
| `data.schema.inference` | 列类型取样推断（每列前 1000 非空值），整列可解析才收窄类型 |
| `data.query.semantics` | 结构化查询（Filter/OrderBy/分页）：类型不匹配行静默出局；未知列名报 InvalidArgs；结果含 total_matched 与 truncated |
| `data.query.no-sql` | 首包查询为内存结构化条件，不生成 SQL；未来外部数据库 SQL 工具走运行时动态生成豁免 |

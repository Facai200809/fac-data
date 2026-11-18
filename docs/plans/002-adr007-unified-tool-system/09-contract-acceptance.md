# 步骤 09：契约登记 + 设计文档同步 + 全量验收

> 文件：`spec/agent-contract.md`、`spec/data-contract.md`、`spec/analysis-contract.md`、`spec/ext-contract.md`、`docs/design/ai-foundation.md`
> 依赖：[步骤 07](./07-agent-registry-ack.md)、[步骤 08](./08-ext-mcp-adapter.md)

---

## 目标

把本计划确立的行为登记为契约（spec/），同步修订设计文档中 Tool 抽象的归属位置，并执行全量验收。

---

## 契约登记内容

### spec/agent-contract.md（新增）

| 标识符 | 描述 |
|-------|------|
| `tool.registry.scene-assembly` | 工具注册表按场景装配 builtin 子集：Ask=数据接入组+分析组；Dashboard/Report=追加产物组；ack 组不注册（沙箱未启用） |
| `tool.registry.name-clash` | 工具名全局唯一；重名时后注册者（外部来源）覆盖 builtin 并记 warn 日志 |
| `tool.registry.unknown-name` | 执行未知工具名返回 `AppError::InvalidArgs`（供循环层回传模型自纠） |
| `tool.ack.skeleton` | ack 组 4 工具（read_file/write_file/run_js/run_python）desc 完整但执行统一返回未启用错误，且不进入任何场景装配 |

### spec/data-contract.md（新增）

| 标识符 | 描述 |
|-------|------|
| `data.scan.workspace` | 数据源发现 = 递归扫描 workspace，跳过 `.facadata/` 与隐藏条目，按 id（相对路径）字典序稳定输出；id 反解经防穿越校验 |
| `data.read.formats` | 支持 Excel（首 sheet 首行表头）/ CSV（首行表头 + 列级类型嗅探强转）/ JSON（顶层对象数组或 NDJSON）；单文件上限 64 MiB，超限报 DataFormat |
| `data.schema.inference` | 列类型取样推断（每列前 1000 非空值），整列可解析才收窄类型 |
| `data.query.semantics` | 结构化查询（Filter/OrderBy/分页）：类型不匹配行静默出局；未知列名报 InvalidArgs；结果含 total_matched 与 truncated |
| `data.query.no-sql` | 首包查询为内存结构化条件，不生成 SQL；未来外部数据库 SQL 工具走运行时动态生成豁免 |

### spec/analysis-contract.md（新增）

| 标识符 | 描述 |
|-------|------|
| `analysis.describe.modes` | 数值列输出六数概括+均值标准差；分类列输出 unique+top10（含 boolean/datetime）；空值计入 missing |
| `analysis.chart.config` | 图表配置 = group by 维度列 + 度量聚合，输出含已聚合 data 数组与 encodings；聚合字段名固定 `<列名>_<agg>`；超 limit 按第一个度量降序截断（不合并 other） |

### spec/ext-contract.md（新增）

| 标识符 | 描述 |
|-------|------|
| `ext.mcp.channel` | MCP 连接抽象为 McpToolChannel（list_tools/call_tool 两方法），真实 rmcp 实现与测试 fake 共用该 trait |
| `ext.mcp.adapter-iso` | adapt 将每个 MCP 工具描述包装为同一 shared::tool::Tool，与 builtin 在注册表中同构执行，循环零分支；MCP 工具名不做前缀改写，冲突交 registry 覆盖规则 |

---

## 设计文档同步修订（docs/design/ai-foundation.md）

1. §2.1 模块结构：`tool.rs` 从 agent 子模块清单移至 shared（`shared/tool.rs`），注明下沉原因（ext 依赖白名单）；§2.1 依赖核对行同步。
2. §3.3 工具抽象：`ToolContext` 字段改为 `workspace: PathBuf`（不持 store 实体）；标注 ToolDesc/ToolOutput/ArtifactRef 定义于 shared。
3. 顶部引言的 ADR 编号笔误顺手修正（`decisions/006-agent-master-loop.md` → `008`、`008-project-conversation-data-model.md` → `006`）。

---

## 全量验收

```bash
cargo check --manifest-path src-tauri/Cargo.toml          # 编译通过
cargo test --manifest-path src-tauri/Cargo.toml --lib     # 单元测试全绿
cargo test --manifest-path src-tauri/Cargo.toml           # 集成测试（agent_registry / ext_mcp_adapter）全绿
python .agents/skills/facai-selfcheck/scripts/selfcheck.py # 依赖红线 / 领域检测 / 契约同步 / 编译全过
```

验收核对清单：

- [ ] `cargo check`、`cargo test`（含 tests/）全部通过
- [ ] selfcheck 无 FAIL（WARN 逐条确认是否误报）
- [ ] 领域红线：agent 内无 calamine/csv/连接初始化；无硬编码 SQL；无 DDL
- [ ] 四份 spec 契约已登记，contract_sync 检测通过
- [ ] ai-foundation.md 已同步（tool.rs 归属、ToolContext 字段）

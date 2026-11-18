# 计划 002：统一工具体系（Tool trait + builtin 基础包）（ADR-007）

> 决策依据：`decisions/007-unified-tool-system.md`
> 设计依据：`docs/design/ai-foundation.md` §2.1（agent 结构）、§3.3（工具抽象与首包清单）、§5（workspace 约定）

## 目标

落地 ADR-007 统一工具体系：`Tool` 抽象下沉 `shared`（修订设计文档的 agent 内定位，使 ext 能实现同一 trait）；builtin 基础包按能力域分组（数据接入组 / 分析组 / 产物组 / ack 骨架）；工具注册表按场景装配子集；ext 提供 MCP→Tool 同构适配器（本计划以 fake channel 验证，真实 rmcp 接入另立计划）。为使首包工具真实可用，本计划同时包含 data / analysis 两模块的最小能力实现（workspace 数据源扫描、三格式解析、结构化查询、描述统计、图表配置生成）。

**范围边界**：不实现 master loop（ADR-008）、上下文压缩（ADR-009）、ack 沙箱执行（JS/Python 嵌入式运行时另立计划，本计划仅交付 ack 工具骨架且不注册进场景）、MCP 真实连接与配置管理（另立计划）、IPC 层（工具不暴露 IPC，由 master loop 计划接线）。

**用户决策记录**（计划前确认）：

1. builtin 数据/分析工具的底层能力**包含在本计划**（避免工具空壳、master loop 可端到端验证）
2. ack 工具包**仅预留骨架**（沙箱整体另立计划）
3. MCP 适配器**做到抽象 + fake server 验证**（真实 rmcp + 配置管理另立计划）
4. Tool 抽象**下沉 shared**（解决设计文档与架构白名单冲突：ext 只能依赖 shared，又要实现同一 Tool trait）

**验证命令**：

```bash
cargo check --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml --lib
cargo test --manifest-path src-tauri/Cargo.toml   # 含集成测试（tests/）
python .agents/skills/facai-selfcheck/scripts/selfcheck.py
```

## 架构总览

```
src-tauri/src/
├── shared/
│   ├── mod.rs              ← 扩展：导出 tool 子模块
│   ├── error.rs            ← 扩展：新增 InvalidArgs / DataFormat / Ext / Internal 变体
│   └── tool.rs             ← [新] Tool trait + ToolDesc / ToolOutput / ArtifactRef / ToolContext
│                              （下沉 shared：ext 可直接实现同一 trait，见决策 4）
├── data/                   ← 最小能力 A：数据接入（本计划新增实现）
│   ├── mod.rs              ← 扩展：门面导出公开 API
│   ├── datasource.rs       ← [新] DataSource/DataKind + scan_workspace + 路径反解防穿越
│   ├── reader.rs           ← [新] Excel/CSV/JSON 三格式解析 → 统一行表示（serde_json 对象）
│   ├── schema.rs           ← [新] 列类型取样推断
│   └── query.rs            ← [新] 结构化过滤/排序/分页查询 + preview
├── analysis/               ← 最小能力 B：分析引擎（本计划新增实现）
│   ├── mod.rs              ← 扩展：门面导出公开 API
│   ├── describe.rs         ← [新] 列级描述统计（数值/分类两形态）
│   └── chart.rs            ← [新] 图表配置生成（group by 聚合 → 自定义 JSON 配置）
├── agent/                  ← 工具体系归口（ADR-007 核心）
│   ├── mod.rs              ← 扩展：导出 registry
│   ├── registry.rs         ← [新] ToolRegistry + Scene 场景装配 + 重名覆盖规则
│   └── tools/
│       ├── mod.rs          ← [新] builtin 组装入口（builtin_tools(scene)）
│       ├── data_tools.rs   ← [新] 数据接入组 4 工具（调 data API）
│       ├── analysis_tools.rs ← [新] 分析组 2 工具（调 data+analysis API）
│       ├── output_tools.rs ← [新] 产物组 save_artifact（写 .facadata/outputs/）
│       └── ack_tools.rs    ← [新] ack 组 4 工具骨架（desc 完整、execute 返回未启用，不注册）
└── ext/                    ← MCP 适配（同构接入）
    ├── mod.rs              ← 扩展：导出 mcp 子模块
    └── mcp/
        ├── mod.rs          ← [新] 门面导出
        └── adapter.rs      ← [新] McpToolChannel trait（连接抽象）+ McpTool（实现 shared Tool）+ adapt()

src-tauri/tests/            ← 集成测试（跨模块链路）
├── common/mod.rs           ← [新] 测试 fixture workspace 构造（样例 xlsx/csv/json）
├── agent_registry.rs       ← [new] registry 装配 / 冲突覆盖 / 工具执行全链路
└── ext_mcp_adapter.rs      ← [new] fake MCP channel → adapt → Tool 调用同构验证
```

## 步骤索引

| 步骤 | 文件 | 内容摘要 | 依赖 |
|------|------|----------|------|
| 01 | [01-shared-tool-abstraction.md](./01-shared-tool-abstraction.md) | Cargo 依赖 + AppError 扩展 + shared::tool 统一 Tool 抽象 | 无 |
| 02 | [02-data-parse.md](./02-data-parse.md) | data：数据源扫描 + 三格式解析 + 列类型推断 | 01 |
| 03 | [03-data-query.md](./03-data-query.md) | data：结构化查询 + preview | 02 |
| 04 | [04-analysis-capability.md](./04-analysis-capability.md) | analysis：描述统计 + 图表配置生成 | 01（与 02/03 可并行） |
| 05 | [05-agent-data-tools.md](./05-agent-data-tools.md) | agent 工具：数据接入组 4 工具 | 01, 03 |
| 06 | [06-agent-analysis-output-tools.md](./06-agent-analysis-output-tools.md) | agent 工具：分析组 2 工具 + 产物组 save_artifact | 01, 04（与 05 可并行） |
| 07 | [07-agent-registry-ack.md](./07-agent-registry-ack.md) | 工具注册表 + 场景装配 + ack 骨架 | 05, 06 |
| 08 | [08-ext-mcp-adapter.md](./08-ext-mcp-adapter.md) | ext MCP 适配器 + fake channel 集成测试 | 01（与 02-07 可并行） |
| 09 | [09-contract-acceptance.md](./09-contract-acceptance.md) | 契约登记（4 份 spec）+ 设计文档同步修订 + 全量验收 | 07, 08 |

## 依赖关系图

```
01 shared Tool 抽象 + 依赖 ──┬─▶ 02 data 解析 ──▶ 03 data 查询 ──▶ 05 data_tools ────────┐
                            │                                                            ├─▶ 07 registry+ack ──┐
                            └─▶ 04 analysis（与 02/03 并行）──▶ 06 analysis/output 工具 ──┘                      ├─▶ 09 契约+验收
                            └─▶ 08 ext MCP 适配（仅依赖 01，与 02-07 并行）──────────────────────────────────────┘
```

## 约定（继承 coding-rule.md）

- **依赖方向**：`shared` 零模块依赖（Tool trait 落 shared 是"跨层共享领域类型放共享层"的合规落点）；`data`/`analysis` 只依赖 shared；`agent`/`ext` 依赖 shared（`agent` 额外可依赖 data/analysis/store/ext）；同层禁互依——分析工具在 agent 层完成 data 类型 → analysis 入参的组装，data/analysis 不互相感知。
- **错误处理**：统一 `shared::error::AppError`，`?` 传播；本计划新增 4 个变体与既有变体同规格（thiserror + Serialize code/message）。
- **数据接入红线**：calamine/csv 等解析器只出现在 `data/`；`domain_checks` 现有 FAIL 检测项继续生效（agent 中禁数据连接/解析器初始化）。
- **SQL 红线**：首包查询为结构化条件（Filter/OrderBy），不涉及 SQL；未来 SQL 工具走"运行时动态生成豁免"。
- **序列化**：对外结构（ToolDesc/ToolOutput/DataSource/QueryResult/ColumnStats 等）统一 `#[serde(rename_all = "camelCase")]`；工具入参用 serde Deserialize 从 JSON Value 反序列化（camelCase）。
- **测试归口**：单元测试内联 `#[cfg(test)]`；跨模块链路（registry 装配、ext 适配）放 `src-tauri/tests/`，共享 fixture 上提 `tests/common/mod.rs`。
- **注释**：公开 API 中文文档注释（Rust `///`）。

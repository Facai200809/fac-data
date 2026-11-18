# 步骤 07：工具注册表（场景装配）+ ack 工具骨架

> 文件：`src-tauri/src/agent/registry.rs`（新建）、`src-tauri/src/agent/mod.rs`、`src-tauri/src/agent/tools/ack_tools.rs`（新建）、`src-tauri/src/agent/tools/mod.rs`、`src-tauri/tests/agent_registry.rs`（新建）、`src-tauri/tests/common/mod.rs`（新建）
> 依赖：[步骤 05](./05-agent-data-tools.md)、[步骤 06](./06-agent-analysis-output-tools.md)（全部工具组就位）

---

## 目标

落地 ADR-007 的汇聚点：`ToolRegistry` 维护工具名 → Tool 映射，按场景装配 builtin 子集，接受外部来源（MCP 等）注册并执行重名覆盖；ack 组交付 4 个工具骨架（desc 完整、执行返回未启用、**不注册**进场景）。

---

## 模块结构

```
src-tauri/src/agent/
├── mod.rs              ← 扩展：pub mod registry; pub mod tools; 导出 Scene / ToolRegistry
├── registry.rs         ← 新建
└── tools/
    ├── mod.rs          ← 扩展：builtin_tools(scene) 最终归位（步骤 05 占位 → 本步骤定稿）
    └── ack_tools.rs    ← 新建：4 个骨架工具

src-tauri/tests/
├── common/mod.rs       ← 新建：fixture workspace（样例 csv/json 文件构造）
└── agent_registry.rs   ← 新建：装配 / 冲突覆盖 / 执行链路集成测试
```

---

## 核心定义

### agent/registry.rs

```rust
/// 会话场景（ADR-008：三场景 = 同一循环 + 不同工具集与系统提示）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scene { Ask, Dashboard, Report }

/// 场景 → builtin 工具组：
/// Ask       = 数据接入组 + 分析组
/// Dashboard = 数据接入组 + 分析组 + 产物组
/// Report    = 数据接入组 + 分析组 + 产物组
/// ack 组不进任何场景（沙箱未启用，见设计要点 2）

pub struct ToolRegistry {
    tools: std::collections::BTreeMap<String, std::sync::Arc<dyn Tool>>,
}

impl ToolRegistry {
    /// 场景装配：注册 builtin 子集，再注册 extra（MCP 等外部来源）。
    /// 装配完成即只读；循环每轮经 descriptions()/execute() 访问。
    pub fn build(scene: Scene, extra: Vec<Arc<dyn Tool>>) -> Result<ToolRegistry, AppError> { /* ... */ }

    /// 注册工具：重名时**后注册者覆盖**（外部来源优先，ADR-007 冲突语义），
    /// 覆盖发生时 tracing::warn! 记录新旧来源名。
    pub fn register(&mut self, tool: Arc<dyn Tool>) -> Result<(), AppError> { /* ... */ }

    /// 全部工具描述（给模型协议用；BTreeMap 保证输出顺序稳定）
    pub fn descriptions(&self) -> Vec<ToolDesc> { /* ... */ }

    pub fn get(&self, name: &str) -> Option<&Arc<dyn Tool>> { /* ... */ }

    /// 统一执行入口：未知工具名 → AppError::InvalidArgs（循环层回传模型自纠）
    pub async fn execute(&self, ctx: &ToolContext, name: &str, args: Value)
        -> Result<ToolOutput, AppError> { /* ... */ }
}
```

### agent/tools/ack_tools.rs（骨架）

```rust
/// ack 组 4 工具：desc 完整定义（含「当前版本未启用」说明），
/// execute 统一返回未启用错误。沙箱落地时仅替换 execute 实现，desc 与注册逻辑不动。
pub struct ReadFileTool;     // workspace 内文件读取（限定 .facadata/outputs 与数据文件）
pub struct WriteFileTool;    // workspace 内文件写入（限定 outputs 目录）
pub struct RunJsTool;        // JS 沙箱脚本执行（rquickjs，白名单库）
pub struct RunPythonTool;    // Python 沙箱脚本执行（pyo3，白名单库）

// execute 统一实现：
// Err(AppError::Internal("ack 工具包尚未启用：脚本沙箱能力将在后续版本提供"))
// ack 启用开关（常量 + 场景装配断言）随沙箱计划引入，本计划不预留配置面。
```

### src-tauri/tests/common/mod.rs（共享 fixture）

```rust
/// 构造临时 workspace：写入样例 sales.csv（含数值/文本/空值列）、people.json（array of objects）
/// 返回 (tempdir 守卫, workspace 路径)。tempdir 守卫随作用域自动清理。
pub struct TestWorkspace { /* tempfile::TempDir + PathBuf */ }
pub fn test_workspace() -> TestWorkspace { /* ... */ }
```

### src-tauri/tests/agent_registry.rs（集成测试）

```
mod common;
// test_registry_scene_ask_contains_data_and_analysis_tools   —— Ask 装配 = 数据组+分析组，无产物组
// test_registry_scene_report_appends_output_tools            —— Report 追加产物组
// test_registry_extra_tool_overrides_builtin_on_name_clash   —— 外部同名工具覆盖 builtin + descriptions 反映新工具
// test_registry_execute_unknown_tool_returns_invalid_args    —— 未知工具 → InvalidArgs
// test_registry_execute_query_data_end_to_end                —— 经 registry 执行 query_data 全链路（真实 csv fixture）
// test_registry_execute_save_artifact_writes_outputs_dir     —— save_artifact 落盘 .facadata/outputs/ 并回传 ArtifactRef
```

---

## 调用关系

```
（未来 ADR-008）master loop
   │ build_registry(scene) + ext MCP extra
   ▼
ToolRegistry::build(scene, extra)
   ├─▶ tools::builtin_tools(scene)          ← 数据组/分析组/产物组按场景组合
   ├─▶ extra: Vec<Arc<dyn Tool>>（ext::mcp::adapt 产物，步骤 08）
   ▼
registry.execute(ctx, name, args)
   ├─ 未知名 ──▶ InvalidArgs
   └─ 命中 ──▶ Tool.execute(ctx, args) ──▶ ToolOutput（单工具失败由调用方决定降级，循环期回传模型）
```

---

## 设计要点

1. **重名覆盖 = 外部优先（ADR-007 原文语义）**：注册顺序即优先级——builtin 先注册、外部后注册覆盖并告警。不引入来源枚举/优先级表：覆盖方向由装配顺序天然表达，warn 日志保证可追溯；若未来需要精细策略（禁覆盖某组）再演进。
2. **ack 骨架不注册进场景**：工具 desc 已完整但能力未启用——若注册，模型会尝试调用并收到失败，浪费轮次且误导；不注册则模型不可见，启用时（沙箱计划）仅在 `builtin_tools` 加一行。骨架保留的价值：trait 实现与 schema 声明先行评审，沙箱计划只替换 execute。
3. **BTreeMap 而非 HashMap**：descriptions 输出顺序确定（测试断言稳定、模型提示词可复现），代价仅 O(log n) 查找——工具数量级（<100）下无所谓性能。
4. **registry 是本计划的唯一状态汇聚点，无 IPC 面**：master loop 计划（ADR-008）将把它接入循环与事件流；本步骤以集成测试验证行为契约，避免提前设计 IPC 生命周期（managed state 归属）造成返工。
5. **集成测试落位**：registry 链路跨 agent/data/analysis/shared 四模块，按 test-rule 归口 `src-tauri/tests/`（文件按被测域命名）；fixture workspace 上提 `tests/common/mod.rs` 供步骤 08 复用。

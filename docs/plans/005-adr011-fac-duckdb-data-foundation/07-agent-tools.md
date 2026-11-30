# 步骤 07：agent 数据工具重写

> 文件：`src-tauri/src/agent/tools/data_tools.rs`、`src-tauri/src/agent/tool.rs` 或 `agent/tools/mod.rs`（ToolContext 扩展）、`src-tauri/src/agent/prompts.rs`
> 依赖：[步骤 04](./04-data-warehouse.md)、[步骤 05](./05-data-import.md)

---

## 目标

数据工具组从"扫描制 4 工具（list/inspect/preview/query）"重写为"注册制 4 工具（list_datasources / inspect_schema / sql_query / import_data）"，全部走 manifest + DuckDB。

---

## 模块结构

```
src-tauri/src/agent/
├── tools/data_tools.rs   ← 整体重写（旧 4 工具中 preview/query 合并为 sql_query）
├── tool.rs               ← ToolContext 增加 warehouse 字段（或等价注入机制，按现有结构落位）
└── prompts.rs            ← 系统提示词注入 manifest 摘要
```

---

## 核心定义

```rust
// agent/tools/data_tools.rs：数据接入组 4 工具（ADR-011 工具面）。
// 全部为 data 公开 API 薄包装；schema 声明沿用 static_desc + OnceLock 模式。

/// 1) list_datasources —— 改读 manifest（不再扫描文件系统）
///    返回：表数组（name/namespace/columns/rowCount/origin/importedAt）
///          + 连接数组（脱敏）+ 脚本数组
pub struct ListDatasourcesTool;   // execute: data::read_manifest → JSON

/// 2) inspect_schema —— manifest 缓存优先，表未登记时报错提示先 import
///    入参：{ table, namespace? }；出参：列 schema 数组
pub struct InspectSchemaTool;

/// 3) sql_query —— preview_data + query_data 合并升级：
///    入参：{ sql }（SELECT/WITH 语句，warehouse.read_query 强制 LIMIT 注入）
///    出参：QueryTable JSON（columns/rows/totalMatched/truncated）
///    desc 文案须说明：只读连接、origin 表物理不可写、列名以 inspect_schema 为准
pub struct SqlQueryTool;          // execute: warehouse.read_query(&a.sql)

/// 4) import_data —— 新增：agent 可触发文件导入
///    入参：{ path, mode?: "replace"|"append", sheet? }
///    约束：仅 workspace 内文件（resolve 校验防穿越）；import_and_register
pub struct ImportDataTool;
```

ToolContext 扩展：

```rust
// agent/tool.rs（或现有定义处）
pub struct ToolContext {
    pub workspace: PathBuf,
    /// DuckDB 网关句柄（app 层项目打开时创建并注入；agent → data 依赖合法）
    pub warehouse: Arc<data::Warehouse>,
    /* 既有字段不变 */
}
```

系统提示词（prompts.rs）新增段落：当前项目数据目录摘要（表名/列/行数/命名空间权限说明），由 list_datasources 同一 manifest 序列化裁剪生成，控制在 token 预算内（表 > 50 个时仅列名+行数）。

---

## 调用关系

```
react_loop ──▶ Tool.execute(ctx) ──┬─ read_manifest（list/inspect）
                                   ├─ ctx.warehouse.read_query（sql_query）
                                   └─ data::import_and_register（import_data）
```

---

## 设计要点

1. **4→4 而非减工具**：preview/query 合并为 sql_query 后能力是超集，腾出的名额给 import_data——agent 可自助接数（"把这个文件导进来分析"一句直达）。
2. **manifest 摘要进系统提示词**：省掉首轮 list_datasources 工具往返，AI 直接带着表目录开答；这是 ADR-011"AI 好交互"的核心兑现点。
3. **import_data 限 workspace 内**：agent 不能引入任意路径文件（安全边界），用户侧任意文件导入走前端 dialog（步骤 09）。
4. 工具入参 schema 沿用 comment 字段规范（≤20 字），description 文案引用 data 模块常量（DEFAULT/MAX 同源，杜绝双写漂移——沿用现有模式）。

---

## 验收

内联单测：list 输出 manifest 全量结构；sql_query 只读（UPDATE 被拒）+ LIMIT 注入；import_data workspace 外路径被拒；inspect 对未登记表报错。`cargo test --lib data_tools` 全绿。

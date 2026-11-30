# 步骤 08：app/datasource.rs —— IPC commands 与 FacManager

> 文件：`src-tauri/src/app/datasource.rs`、`src-tauri/src/app/mod.rs`、`src-tauri/src/shared/dto/datasource.rs`
> 依赖：[步骤 02](./02-store-conf-kv.md)、[步骤 04](./04-data-warehouse.md)、[步骤 05](./05-data-import.md)、[步骤 06](./06-data-connections.md)

---

## 目标

数据源管理的 IPC 桥接层：Warehouse 生命周期管理（FacManager 状态）+ 导入/列表/预览/删表/连接 CRUD commands + agent 会话发起时的 warehouse 注入。

---

## 模块结构

```
src-tauri/src/app/
├── datasource.rs              ← 新增（commands + FacManager）
├── mod.rs                     ← 注册 commands + manage(FacManager)
└── agent.rs                   ← 改造：会话发起时从 FacManager 取 warehouse 注入 ToolContext
src-tauri/src/shared/dto/
└── datasource.rs              ← 新增（IPC DTO，serde camelCase）
```

---

## 核心定义

```rust
// app/datasource.rs：数据源管理 IPC 层。编排 store(盐) ↔ data(warehouse/connections)，
// 是 data 与 store 之间的合法汇聚点（同层禁互依，协作经 app）。

/// Warehouse 生命周期管理（tauri manage 的全局状态）：
/// 按 workspace 根路径缓存 Warehouse，项目切换/会话发起时惰性 open
pub struct FacManager {
    warehouses: Mutex<HashMap<PathBuf, Arc<Warehouse>>>,
}

impl FacManager {
    /// 取（或创建）warehouse：locate/ensure_skeleton → open → 缓存
    pub async fn warehouse_for(&self, workspace: &Path) -> Result<Arc<Warehouse>, AppError>;
    /// 项目关闭/退出时逐个 shutdown（checkpoint）
    pub async fn shutdown_all(&self);
}

// shared/dto/datasource.rs：IPC DTO（前端 types/data.ts 镜像）
pub struct TableDto { /* name/namespace/columns/rowCount/origin/importedAt/importMode */ }
pub struct QueryTableDto { /* columns/rows/totalMatched/truncated */ }
pub struct ImportReportDto { /* table/namespace/rowCount/columns */ }
pub struct ConnectionDto { /* id/kind/host/port/database/user/secretState: ok|broken */ }
```

commands（全部经 `lib` 层调用，前端不直接 invoke）：

```rust
/// 项目打开/数据页首访：确保 .fac 骨架 + 打开 warehouse + 初始化连接注册表
#[tauri::command] async fn fac_open(workspace: PathBuf) -> Result<FacStatusDto, AppError>

/// 表列表（manifest → DTO）
#[tauri::command] async fn fac_list_tables(workspace: PathBuf) -> Result<Vec<TableDto>, AppError>

/// 表预览（只读 SQL LIMIT，供前端表格）
#[tauri::command] async fn fac_preview_table(workspace: PathBuf, table: String,
                          namespace: TableNamespace, limit: usize) -> Result<QueryTableDto, AppError>

/// 导入文件（前端 dialog 已选路径；内部 import_and_register）
#[tauri::command] async fn fac_import_file(workspace: PathBuf, path: PathBuf,
                        mode: ImportMode, sheet: Option<String>) -> Result<ImportReportDto, AppError>

/// 删表（含 manifest 同步）
#[tauri::command] async fn fac_drop_table(workspace: PathBuf, table: String,
                       namespace: TableNamespace) -> Result<(), AppError>

/// 连接 CRUD（凭证加密落盘 + manifest 登记）
#[tauri::command] async fn fac_add_connection(workspace: PathBuf, input: NewConnectionDto) -> Result<ConnectionDto, AppError>
#[tauri::command] async fn fac_list_connections(workspace: PathBuf) -> Result<Vec<ConnectionDto>, AppError>
#[tauri::command] async fn fac_remove_connection(workspace: PathBuf, id: String) -> Result<(), AppError>
```

---

## 调用关系

```
前端 lib/data.ts ──IPC──▶ app/datasource.rs ──┬▶ data::ensure_skeleton / read_manifest
                                              ├▶ FacManager ─▶ data::Warehouse
                                              ├▶ data::import_and_register / drop_table_and_register
                                              └▶ store::conf_kv::get_or_create_salt ─▶ data::ConnectionRegistry
app/agent.rs ──▶ FacManager.warehouse_for ──▶ ToolContext.warehouse（步骤 07）
```

---

## 设计要点

1. **FacManager 是 app 持有的唯一 warehouse 状态**：前端页面与 agent 会话共享同一实例，杜绝多套状态副本（用户历史偏好：状态收口）。
2. **编排放 app 的合法性**：store 读盐 → data 注册表是跨同层模块协作，ARCHITECTURE 明确此类协作必须经 app。
3. **DTO 与 manifest 内部类型分离**：manifest 类型是 data 模块内部事实，DTO 是 IPC 契约，两者独立演进；字段名 camelCase 由 serde 统一。
4. **fac_open 幂等**：页面刷新/重复调用不重复建骨架或 open 第二实例（FacManager 缓存键 = workspace 路径）。
5. workspace 参数由前端传项目路径（沿用现有 agent.rs 的 workspace 定位逻辑，保持一致来源）。

---

## 验收

`cargo check` 编译通过；内联单测：FacManager 同 workspace 二次调用同实例；fac_import_file → fac_list_tables → fac_preview_table 链路（用临时 workspace + 测试 xlsx）；连接 add/list/remove roundtrip。app/mod.rs 注册齐全。

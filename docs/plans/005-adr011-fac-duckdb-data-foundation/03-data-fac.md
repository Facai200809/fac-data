# 步骤 03：data/fac.rs —— .fac 骨架与 manifest

> 文件：`src-tauri/src/data/fac.rs`、`src-tauri/src/data/mod.rs`
> 依赖：无（并行起点）

---

## 目标

定义 `.fac` 目录契约：骨架创建（幂等）、fac.json 版本管理、manifest.json 读写（原子），以及 datasource.rs 扫描制的废止改造。

---

## 模块结构

```
src-tauri/src/data/
├── fac.rs          ← 新增（本步骤核心）
├── mod.rs          ← pub use 更新
├── datasource.rs   ← 改造：scan_workspace 删除；resolve 保留（origin 文件定位仍需防穿越）
└── schema.rs       ← 保留不动（manifest 列推断复用 ColumnSchema/inspect）
```

同时全局替换 `.facadata` → `.fac`（datasource.rs 注释与测试、相关 spec 引用）。

---

## 核心定义

```rust
// data/fac.rs：.fac 目录契约（ADR-011）。骨架幂等创建；manifest 为 AI 的目录页，
// 任何导入/删表/建连接操作后由调用方同步；启动时以 db 为准校正。

pub const FAC_DIR_NAME: &str = ".fac";
pub const MANIFEST_FILE: &str = "manifest.json";
pub const FAC_CONFIG_FILE: &str = "fac.json";
pub const FAC_SCHEMA_VERSION: u32 = 1;
/// manifest 与 db 对账的容差上限（行数偏差超过则校正）
pub const MANIFEST_ROW_COUNT_TOLERANCE: u64 = 0;

/// .fac 布局：一次解析，处处使用（db 路径、manifest 路径、origin/script 目录）
pub struct FacLayout {
    pub root: PathBuf,            // workspace/.fac
    pub db: PathBuf,              // datasource.db
    pub manifest: PathBuf,        // manifest.json
    pub origin_dir: PathBuf,      // origin/
    pub script_dir: PathBuf,
}

/// 表命名空间（ADR-011 三 schema 写权限模型）
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum TableNamespace { Origin, Derived, Metrics }

/// 数据来源引用（血缘）
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum OriginRef {
    File { path: String, sheet: Option<String> },   // workspace 相对路径
    Connection { connection_id: String },           // 外部库（本期仅注册）
    Derived { from: Vec<String> },                  // 脚本/查询产物
}

/// manifest 单表登记项
#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct TableEntry {
    pub name: String,             // db 内表名（不含 schema 前缀）
    pub namespace: TableNamespace,
    pub columns: Vec<ColumnSchema>,   // 复用 schema.rs
    pub row_count: u64,
    pub origin: OriginRef,
    pub imported_at: DateTime<Utc>,
    pub import_mode: ImportMode,      // replace | append（import.rs 定义，此处引用）
}

/// 外部连接登记项（非敏感参数；凭证在 connections.json 密文，见步骤 06）
#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionEntry {
    pub id: String,               // UUID
    pub kind: String,             // postgres | mysql | sqlite（本期仅注册不连接）
    pub host: String,
    pub port: u16,
    pub database: String,
    pub user: String,
}

/// 脚本登记项（本期仅结构预留，run_script 未实现）
#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ScriptEntry {
    pub name: String,
    pub io: ScriptIo,             // { reads: Vec<String>, writes: Vec<String> }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub schema_version: u32,
    pub tables: Vec<TableEntry>,
    pub connections: Vec<ConnectionEntry>,
    pub scripts: Vec<ScriptEntry>,
}

/// 幂等创建 .fac 骨架：目录 + fac.json(schemaVersion) + 空 manifest。
/// 已存在且 fac.json 版本 ≤ 当前 → 不动；版本 > 当前 → InvalidPath（旧版应用打开新结构）。
pub fn ensure_skeleton(workspace: &Path) -> Result<FacLayout, AppError>;

/// 定位 .fac（不创建）；未初始化 → AppError::NotFound（提示先调用 ensure_skeleton）
pub fn locate(workspace: &Path) -> Result<FacLayout, AppError>;

/// 读 manifest；文件不存在 → 空白 manifest（容错首启）
pub fn read_manifest(layout: &FacLayout) -> Result<Manifest, AppError>;

/// 原子写 manifest：写 tmp → rename 覆盖（防写一半损坏）
pub fn write_manifest(layout: &FacLayout, manifest: &Manifest) -> Result<(), AppError>;
```

---

## 调用关系

```
app/datasource.rs (步骤08) ──▶ ensure_skeleton / locate
data/warehouse.rs (步骤04) ──▶ locate（拿 db 路径）
data/import.rs    (步骤05) ──▶ read_manifest / write_manifest（登记 TableEntry）
data/connections.rs(步骤06) ──▶ write_manifest（登记 ConnectionEntry）
agent/tools       (步骤07) ──▶ read_manifest（list_datasources / inspect_schema）
```

---

## 设计要点

1. **manifest 是注册制的唯一事实面**：db 是数据事实源，manifest 是"目录事实源"；两者对账（步骤 04/05）以 db 为准校正 manifest，manifest 永不单独成为数据。
2. **原子写**：manifest 由多入口写（导入/删表/连接/脚本），rename 原子性防并发写坏 JSON。
3. **fac.json 独立于 manifest**：结构版本与内容解耦，将来目录迁移（schemaVersion 2）有干净钩子。
4. **datasource.rs 只删 scan 不删 resolve**：resolve 的防穿越校验对 origin 文件导入仍有价值（导入源文件路径安全）。
5. 复用优先：ColumnSchema / inspect 直接复用 schema.rs，不另造列推断。

---

## 验收

内联单测：骨架幂等（两次调用无副作用）、manifest roundtrip（write→read 相等）、原子写后无 tmp 残留、版本高于当前报错、TableNamespace serde 形态（camelCase）。

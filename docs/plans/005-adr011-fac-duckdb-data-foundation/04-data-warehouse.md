# 步骤 04：data/warehouse.rs —— DuckDB 实例与读写网关

> 文件：`src-tauri/src/data/warehouse.rs`、`src-tauri/src/data/mod.rs`、`src-tauri/Cargo.toml`
> 依赖：[步骤 03](./03-data-fac.md)（db 路径来自 FacLayout）

---

## 目标

封装 DuckDB 生命周期：单实例、写 actor（mpsc 队列串行写）、多连接并发读网关、内存硬约束、三 schema 初始化。

---

## 模块结构

```
src-tauri/src/data/
├── warehouse.rs    ← 新增（本步骤核心）
└── mod.rs          ← pub use 更新
```

Cargo 新增：`duckdb = { version = "~1.10505.0", features = ["bundled"] }`（官方 rust client，版本号与内核对齐）；CI 侧同步配置 sccache 缓存。

---

## 核心定义

```rust
// data/warehouse.rs：DuckDB 单一事实源的进程内网关（ADR-011）。
// DuckDB 跨进程单写者；应用是唯一写者，"写排队"在进程内用 actor 实现。

/// 内存上限：系统内存 50-60%（官方默认 80% 偏激进，桌面端保守）
pub const MEMORY_LIMIT_RATIO: f64 = 0.55;
/// 读查询默认 LIMIT 注入值（sql_query 工具的防失控兜底）
pub const READ_QUERY_MAX_ROWS: usize = 10_000;

/// 写作业（actor 队列消息，one-shot 回执）
pub enum WriteJob {
    Import { table: String, namespace: TableNamespace, mode: ImportMode,
             source: ImportSource, reply: oneshot::Sender<Result<ImportReport, AppError>> },
    DropTable { namespace: TableNamespace, table: String,
                reply: oneshot::Sender<Result<u64, AppError>> },
}

/// 读查询结果（Arrow → 统一表形态，前端与 agent 工具共用）
pub struct QueryTable {
    pub columns: Vec<ColumnSchema>,
    pub rows: Vec<Row>,          // 复用 reader.rs 的 Row 别名
    pub total_matched: u64,      // LIMIT 前总数
    pub truncated: bool,
}

pub struct Warehouse { /* 内部：Database 引用 + 写 actor JoinHandle + mpsc Sender */ }

impl Warehouse {
    /// 打开（或创建）db：SET memory_limit（按 MEMORY_LIMIT_RATIO 计算）、
    /// temp_directory 指向系统临时目录、建 origin/derived/metrics 三 schema。
    /// 文件被其他进程锁定 → AppError::InvalidPath（附"已被外部工具占用"语义文案）
    pub fn open(layout: &FacLayout) -> Result<Arc<Warehouse>, AppError>;

    /// 只读查询（connection 以 access_mode=READ_ONLY 打开）：
    /// - SQL 交给 duckdb prepared statement 执行（运行时拼装豁免同 ADR-011 口径）
    /// - 自动包裹 LIMIT 注入（READ_QUERY_MAX_ROWS）与 total_matched 统计
    /// - 仅允许 SELECT / WITH / DESCRIBE / SHOW / PRAGMA 开头（写语句 → InvalidArgs）
    pub async fn read_query(&self, sql: &str) -> Result<QueryTable, AppError>;

    /// 提交写作业入队，等待 actor 执行完毕的回执（调用方语义 = "排队后同步完成"）
    pub async fn submit_write(&self, job: WriteJob) -> Result<JobOutcome, AppError>;

    /// manifest 对账：DESCRIBE 全部表 → 与 manifest 比对（表在 db 不在 manifest → 补登；
    /// 行数偏差超容差 → 校正），返回校正后的 Manifest
    pub async fn reconcile(&self, manifest: &Manifest) -> Result<Manifest, AppError>;

    /// 关闭（应用退出/项目切换）：触发 checkpoint 后关库
    pub async fn shutdown(&self) -> Result<(), AppError>;
}
```

---

## 调用关系

```
app/FacManager (步骤08) ──▶ Warehouse::open(layout)
agent/tools/sql_query (步骤07) ──▶ read_query（只读）
agent/tools/import_data (步骤07) ──▶ submit_write(Import)
data/import.rs (步骤05) ──▶ 被 Import job 内部调用（COPY/INSERT 执行）
app/datasource.rs (步骤08) ──▶ submit_write(DropTable) / reconcile
```

---

## 设计要点

1. **写 actor 是"排队不拒绝"的落点**：所有写经 mpsc 串行，天然消除 DuckDB 乐观锁冲突（同表并发编辑报 transaction conflict 的问题在队列层就不存在）；读走独立连接不受写阻塞。
2. **写权限执行点是连接属性**：读连接 `access_mode=READ_ONLY`，agent 即使生成 UPDATE 也物理不可执行——三 schema 约束不靠提示词自觉。
3. **SELECT 前缀白名单**：读网关按语句首词校验，写语义语句在入口拒绝（双保险，与只读连接互补）。
4. **memory_limit 按 ratio 计算**：用 `sysinfo` 或简化为固定档位（实现时定），避免容器/虚拟机环境读总内存失真。
5. **reconcile 解决"manifest 漂移"**：外部工具改了 db（只读打开场景）或历史 bug 导致漂移，启动对账以 db 为准。
6. 复用优先：QueryTable 复用 `Row` 别名与 `ColumnSchema`，agent 工具与前端预览共用同一结果形态，消灭两套转换。

---

## 验收

内联单测（内存库 `:memory:` 变体）：open 建三 schema；写作业串行（并发 submit 同表不冲突）；read_query LIMIT 注入与 truncated 标记；写语句被拒绝；reconcile 补登/校正行为；文件锁冲突错误文案。

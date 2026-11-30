// data/fac.rs：.fac 目录契约（ADR-011）。
// 职责：骨架幂等创建、fac.json 结构版本管理、manifest.json 读写（原子写）。
// manifest 是注册制的"目录事实源"（AI 的目录页）：db 是数据事实源，任何导入/删表/
// 建连接/跑脚本操作后由调用方同步 manifest，与 db 对账以 db 为准（步骤 04/05），
// manifest 永不单独成为数据。本文件只管契约文件形态，不观数据内容本身。

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::data::schema::ColumnSchema;
use crate::shared::error::AppError;

/// .fac 目录名（项目数据契约根，替换旧 .facadata；产物目录 outputs 也并入 .fac）
pub const FAC_DIR_NAME: &str = ".fac";
/// AI 产物目录名（.fac/outputs，原 .facadata/outputs 迁入，ADR-006 语义不变）
pub const OUTPUTS_DIR: &str = "outputs";
/// DuckDB 主库文件名（步骤 04 创建）
pub const DB_FILE: &str = "datasource.db";
/// manifest 注册表文件名
pub const MANIFEST_FILE: &str = "manifest.json";
/// 结构版本文件名
pub const FAC_CONFIG_FILE: &str = "fac.json";
/// 当前 .fac 结构版本
pub const FAC_SCHEMA_VERSION: u32 = 1;
/// manifest 与 db 对账的容差上限（行数偏差超过则校正）
pub const MANIFEST_ROW_COUNT_TOLERANCE: u64 = 0;

/// 原子写 manifest 的临时文件后缀（tmp → rename 覆盖）
const TMP_SUFFIX: &str = "tmp";

/// .fac 布局：一次解析，处处使用（db 路径、manifest 路径、origin/script 目录）
#[derive(Debug, Clone)]
pub struct FacLayout {
    /// workspace/.fac 根目录
    pub root: PathBuf,
    /// DuckDB 主库路径（datasource.db）
    pub db: PathBuf,
    /// manifest.json 路径
    pub manifest: PathBuf,
    /// origin/ 目录（原始数据文件 + connections.json 加密凭证）
    pub origin_dir: PathBuf,
    /// script/ 目录（SQL-first 数据处理脚本）
    pub script_dir: PathBuf,
}

/// fac.json 内容：结构版本（项目级配置预留字段位）
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FacConfig {
    schema_version: u32,
}

/// 表命名空间（ADR-011 三 schema 写权限模型：origin 只读 / derived 可写 / metrics 脚本可写）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TableNamespace {
    Origin,
    Derived,
    Metrics,
}

impl TableNamespace {
    /// schema 展示名（origin/derived/metrics；app/DTO 层与 warehouse 拼装共用）
    pub fn schema_name(&self) -> &'static str {
        match self {
            TableNamespace::Origin => "origin",
            TableNamespace::Derived => "derived",
            TableNamespace::Metrics => "metrics",
        }
    }
}

/// 数据来源引用（血缘）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum OriginRef {
    /// workspace 内文件（相对路径；导入时 sheet 定位 xlsx 工作表）
    File { path: String, sheet: Option<String> },
    /// 外部库（本期仅注册不连接）
    Connection { connection_id: String },
    /// 脚本/查询产物
    Derived { from: Vec<String> },
}

/// manifest 单表登记项（导入语义只有新建/更新，无模式字段；旧 manifest 的
/// importMode 字段由 serde 自动忽略，天然兼容）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableEntry {
    /// db 内表名（不含 schema 前缀）
    pub name: String,
    pub namespace: TableNamespace,
    /// 列 schema（复用 schema.rs 推断产物，manifest 列推断共用同一口径）
    pub columns: Vec<ColumnSchema>,
    pub row_count: u64,
    pub origin: OriginRef,
    pub imported_at: DateTime<Utc>,
}

/// 数据源登记项（用户视角的数据源条目；namespace + table 关联 manifest.tables 物理表）。
/// 同表重导入 upsert（保留用户改过的 name/alias，仅刷新 updated_at），删表同步移除；
/// 行数不落登记表（由 IPC 层 join tables 现算，表失效回 null）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataSourceEntry {
    /// UUID
    pub id: String,
    /// 数据源名称（导入表单可填，缺省取源文件原名 stem）
    pub name: String,
    /// 显示别名（可空；展示侧 alias ?? name）
    pub alias: Option<String>,
    /// 源路径（workspace 相对路径，血缘 OriginRef::File.path 快照）
    pub source: String,
    pub namespace: TableNamespace,
    /// DuckDB 对应表名（归一化名）
    pub table: String,
    pub updated_at: DateTime<Utc>,
}

/// 外部连接登记项（非敏感参数；凭证在 connections.json 密文，见步骤 06）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionEntry {
    /// UUID
    pub id: String,
    /// postgres | mysql | sqlite（本期仅注册不连接）
    pub kind: String,
    pub host: String,
    pub port: u16,
    pub database: String,
    pub user: String,
}

/// 脚本 IO 声明（reads/writes 均为 "namespace.table" 形态）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptIo {
    pub reads: Vec<String>,
    pub writes: Vec<String>,
}

/// 脚本登记项（本期仅结构预留，run_script 未实现）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptEntry {
    pub name: String,
    pub io: ScriptIo,
}

/// manifest：数据源/表/连接/脚本注册表（schema_version 随 fac.json 独立演进）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub schema_version: u32,
    pub tables: Vec<TableEntry>,
    /// 数据源登记表（用户视角条目；serde default 兼容无此字段的旧 manifest）
    #[serde(default)]
    pub datasources: Vec<DataSourceEntry>,
    pub connections: Vec<ConnectionEntry>,
    pub scripts: Vec<ScriptEntry>,
}

/// 由 workspace 解析 .fac 全布局（纯路径拼装，不做存在性检查）
fn layout_of(workspace: &Path) -> FacLayout {
    let root = workspace.join(FAC_DIR_NAME);
    FacLayout {
        db: root.join(DB_FILE),
        manifest: root.join(MANIFEST_FILE),
        origin_dir: root.join("origin"),
        script_dir: root.join("script"),
        root,
    }
}

/// 幂等创建/补全 .fac 骨架（三态语义）：
/// - 完整（fac.json / manifest / 库文件 / 各目录齐备）→ 全部跳过，无写副作用
/// - 不存在 → 全量创建（origin/script/rule/render/outputs 目录 + fac.json(schemaVersion)
///   + 空 manifest + 合法空 DuckDB 库）
/// - 残缺 → 仅补全缺失项（create_dir_all 幂等；fac.json / manifest / 库文件缺失才写，
///   已有内容一律不动）
/// fac.json 版本 > 当前 → InvalidPath（旧版应用打开新结构，防降级写坏目录），先拒绝后补全。
pub fn ensure_skeleton(workspace: &Path) -> Result<FacLayout, AppError> {
    let lay = layout_of(workspace);
    let config_path = lay.root.join(FAC_CONFIG_FILE);
    if config_path.is_file() {
        let raw = std::fs::read_to_string(&config_path)?;
        let existing: FacConfig = serde_json::from_str(&raw)
            .map_err(|e| AppError::DataFormat(format!("fac.json 解析失败: {e}")))?;
        if existing.schema_version > FAC_SCHEMA_VERSION {
            return Err(AppError::InvalidPath(format!(
                ".fac 结构版本 {} 高于当前应用支持版本 {}（旧版应用打开新结构）",
                existing.schema_version, FAC_SCHEMA_VERSION
            )));
        }
        // 版本兼容 → 进入补全流程（完整时各步骤均为空操作）
    }
    // 目录补全：create_dir_all 幂等（已存在不报错）
    std::fs::create_dir_all(&lay.root)?;
    // rule/ render/ 本期仅建目录（ADR-011 §3），FacLayout 不暴露；
    // outputs/ 为 AI 产物目录（ADR-006），随骨架一并创建
    for dir in [
        &lay.origin_dir,
        &lay.script_dir,
        &lay.root.join("rule"),
        &lay.root.join("render"),
        &lay.root.join(OUTPUTS_DIR),
    ] {
        std::fs::create_dir_all(dir)?;
    }
    // fac.json / manifest 缺失才写（存在则保留原内容）
    if !config_path.is_file() {
        let config_raw = serde_json::to_string_pretty(&FacConfig { schema_version: FAC_SCHEMA_VERSION })
            .map_err(|e| AppError::Internal(format!("fac.json 序列化失败: {e}")))?;
        std::fs::write(&config_path, config_raw)?;
    }
    if !lay.manifest.is_file() {
        let manifest_raw = serde_json::to_string_pretty(&Manifest::default())
            .map_err(|e| AppError::Internal(format!("manifest 序列化失败: {e}")))?;
        std::fs::write(&lay.manifest, manifest_raw)?;
    }
    // 库文件缺失才创建合法空库（存在不动；warehouse::ensure_db_file 建后即关）
    if !lay.db.is_file() {
        crate::data::warehouse::ensure_db_file(&lay)?;
    }
    Ok(lay)
}

/// 定位 .fac（不创建）；未初始化（fac.json 缺失）→ `AppError::NotFound`
/// （提示先调用 ensure_skeleton）。
pub fn locate(workspace: &Path) -> Result<FacLayout, AppError> {
    let lay = layout_of(workspace);
    if !lay.root.join(FAC_CONFIG_FILE).is_file() {
        return Err(AppError::NotFound(format!(
            ".fac 未初始化（{} 缺失），请先调用 ensure_skeleton",
            FAC_CONFIG_FILE
        )));
    }
    Ok(lay)
}

/// 读 manifest；文件不存在 → 空白 manifest（容错首启）
pub fn read_manifest(layout: &FacLayout) -> Result<Manifest, AppError> {
    if !layout.manifest.is_file() {
        return Ok(Manifest::default());
    }
    let raw = std::fs::read_to_string(&layout.manifest)?;
    serde_json::from_str(&raw)
        .map_err(|e| AppError::DataFormat(format!("manifest.json 解析失败: {e}")))
}

/// 原子写 manifest：写 tmp → rename 覆盖（防写一半损坏；manifest 由导入/删表/连接/脚本
/// 多入口写，rename 原子性是并发安全的底线）。
pub fn write_manifest(layout: &FacLayout, manifest: &Manifest) -> Result<(), AppError> {
    let raw = serde_json::to_string_pretty(manifest)
        .map_err(|e| AppError::Internal(format!("manifest 序列化失败: {e}")))?;
    let tmp = layout.manifest.with_extension(TMP_SUFFIX);
    std::fs::write(&tmp, raw)?;
    if let Err(e) = std::fs::rename(&tmp, &layout.manifest) {
        // rename 失败清理 tmp 避免残留半成品（清理是副作用调用，失败无碍，主错误上抛）
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::schema::ColumnType;

    /// 构造含全命名空间与三类血缘的样例 manifest
    fn sample_manifest() -> Manifest {
        let mk_entry = |name: &str, ns: TableNamespace, origin: OriginRef| TableEntry {
            name: name.to_string(),
            namespace: ns,
            columns: vec![
                ColumnSchema { name: "amount".into(), ty: ColumnType::Float },
                ColumnSchema { name: "city".into(), ty: ColumnType::Text },
            ],
            row_count: 128_394,
            origin,
            imported_at: Utc::now(),
        };
        Manifest {
            schema_version: FAC_SCHEMA_VERSION,
            tables: vec![
                mk_entry("sales_2026", TableNamespace::Origin, OriginRef::File {
                    path: "origin/sales_2026.xlsx".into(),
                    sheet: Some("Sheet1".into()),
                }),
                mk_entry("cleaned", TableNamespace::Derived, OriginRef::Derived {
                    from: vec!["origin.sales_2026".into()],
                }),
                mk_entry("dau", TableNamespace::Metrics, OriginRef::Connection {
                    connection_id: "conn-1".into(),
                }),
            ],
            datasources: vec![DataSourceEntry {
                id: "ds-1".into(),
                name: "销售数据 2026".into(),
                alias: Some("2026 销售".into()),
                source: "origin/sales_2026.xlsx".into(),
                namespace: TableNamespace::Origin,
                table: "sales_2026".into(),
                updated_at: Utc::now(),
            }],
            connections: vec![ConnectionEntry {
                id: "conn-1".into(),
                kind: "postgres".into(),
                host: "db.example.com".into(),
                port: 5432,
                database: "shop".into(),
                user: "analyst".into(),
            }],
            scripts: vec![ScriptEntry {
                name: "dau.sql".into(),
                io: ScriptIo {
                    reads: vec!["origin.sales_2026".into()],
                    writes: vec!["metrics.dau".into()],
                },
            }],
        }
    }

    /// 骨架创建：布局路径正确、fac.json + 空 manifest 落盘、rule/render 仅建目录、
    /// 库文件为合法空 DuckDB；二次调用无副作用（文件内容不变）
    #[test]
    fn test_ensure_skeleton_idempotent() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let ws = tmp.path();

        let lay = ensure_skeleton(ws).expect("首次创建");
        assert_eq!(lay.root, ws.join(".fac"));
        assert_eq!(lay.db, ws.join(".fac").join("datasource.db"));
        assert_eq!(lay.manifest, ws.join(".fac").join("manifest.json"));
        assert!(lay.origin_dir.is_dir() && lay.script_dir.is_dir());
        assert!(lay.root.join("rule").is_dir() && lay.root.join("render").is_dir());
        assert!(lay.root.join("outputs").is_dir());
        assert!(lay.root.join(FAC_CONFIG_FILE).is_file());
        assert!(lay.db.is_file(), "库文件应在骨架创建时就位");
        // manifest 为空白骨架
        let blank = read_manifest(&lay).expect("读空白 manifest");
        assert_eq!(blank, Manifest::default());

        // 二次调用无副作用：全部文件内容保持不变
        let config = std::fs::read_to_string(&lay.root.join(FAC_CONFIG_FILE)).expect("读 fac.json");
        let manifest = std::fs::read_to_string(&lay.manifest).expect("读 manifest");
        let db_len = std::fs::metadata(&lay.db).expect("db 元数据").len();
        ensure_skeleton(ws).expect("二次创建");
        assert_eq!(
            std::fs::read_to_string(&lay.root.join(FAC_CONFIG_FILE)).expect("重读 fac.json"),
            config
        );
        assert_eq!(std::fs::read_to_string(&lay.manifest).expect("重读 manifest"), manifest);
        assert_eq!(std::fs::metadata(&lay.db).expect("db 元数据").len(), db_len, "库文件不得被重建");
    }

    /// 三态幂等之"残缺补全"：删除 outputs 目录、manifest、库文件后重跑 ensure_skeleton，
    /// 仅缺失项被补回，fac.json 原内容不动
    #[test]
    fn test_ensure_skeleton_repairs_partial_skeleton() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let ws = tmp.path();
        ensure_skeleton(ws).expect("初始化");

        let config_before =
            std::fs::read_to_string(ws.join(".fac").join(FAC_CONFIG_FILE)).expect("读 fac.json");
        std::fs::remove_dir_all(ws.join(".fac").join("outputs")).expect("删 outputs");
        std::fs::remove_file(ws.join(".fac").join("manifest.json")).expect("删 manifest");
        std::fs::remove_file(ws.join(".fac").join("datasource.db")).expect("删库文件");

        let lay = ensure_skeleton(ws).expect("残缺补全");
        assert!(ws.join(".fac").join("outputs").is_dir(), "outputs 目录应补回");
        let blank = read_manifest(&lay).expect("manifest 应补回为空白");
        assert_eq!(blank, Manifest::default());
        assert!(lay.db.is_file(), "库文件应补回");
        assert_eq!(
            std::fs::read_to_string(ws.join(".fac").join(FAC_CONFIG_FILE)).expect("重读 fac.json"),
            config_before,
            "fac.json 不得被覆盖"
        );
    }

    /// fac.json 版本高于当前 → InvalidPath（旧版应用打开新结构）
    #[test]
    fn test_ensure_skeleton_rejects_newer_version() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let ws = tmp.path();
        ensure_skeleton(ws).expect("初始化");
        std::fs::write(
            ws.join(".fac").join(FAC_CONFIG_FILE),
            r#"{"schemaVersion": 999}"#,
        )
        .expect("改写版本");
        let err = ensure_skeleton(ws).expect_err("必须拒绝");
        assert!(matches!(err, AppError::InvalidPath(_)), "got: {err:?}");
    }

    /// locate：已初始化返回布局；未初始化 → NotFound（提示先 ensure_skeleton）
    #[test]
    fn test_locate_uninitialized_not_found() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let ws = tmp.path();
        let err = locate(ws).expect_err("未初始化必须报错");
        assert!(matches!(err, AppError::NotFound(_)), "got: {err:?}");

        ensure_skeleton(ws).expect("初始化");
        let lay = locate(ws).expect("初始化后定位");
        assert_eq!(lay.root, ws.join(".fac"));
    }

    /// manifest roundtrip：write → read 与原值相等（含三类血缘与全命名空间）
    #[test]
    fn test_manifest_roundtrip() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let lay = ensure_skeleton(tmp.path()).expect("初始化");
        let manifest = sample_manifest();
        write_manifest(&lay, &manifest).expect("写入");
        assert_eq!(read_manifest(&lay).expect("读回"), manifest);
    }

    /// 原子写：写后无 tmp 残留
    #[test]
    fn test_write_manifest_leaves_no_tmp_residue() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let lay = ensure_skeleton(tmp.path()).expect("初始化");
        write_manifest(&lay, &sample_manifest()).expect("写入");
        let entries = std::fs::read_dir(&lay.root)
            .expect("列目录")
            .map(|e| e.expect("entry").file_name().to_string_lossy().to_string())
            .collect::<Vec<_>>();
        assert!(
            !entries.iter().any(|n| n.ends_with(TMP_SUFFIX)),
            "tmp 残留: {entries:?}"
        );
    }

    /// manifest 文件缺失 → 空白 manifest（容错首启）
    #[test]
    fn test_read_manifest_missing_is_blank() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let lay = layout_of(tmp.path());
        assert_eq!(read_manifest(&lay).expect("容错读"), Manifest::default());
    }

    /// 旧格式 manifest（无 datasources 字段、tables 含已废止的 importMode 字段）可解析
    /// （向后兼容：缺省字段补空、未知字段忽略）
    #[test]
    fn test_read_manifest_legacy_without_datasources() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let lay = ensure_skeleton(tmp.path()).expect("初始化");
        let legacy = r#"{
            "schemaVersion": 1,
            "tables": [{
                "name": "sales",
                "namespace": "origin",
                "columns": [],
                "rowCount": 3,
                "origin": {"type": "file", "path": "sales.csv"},
                "importedAt": "2026-11-24T10:00:00Z",
                "importMode": "replace"
            }],
            "connections": [],
            "scripts": []
        }"#;
        std::fs::write(&lay.manifest, legacy).expect("写旧格式 manifest");
        let manifest = read_manifest(&lay).expect("旧格式应可解析");
        assert!(manifest.datasources.is_empty(), "datasources 应缺省为空");
        assert_eq!(manifest.tables.len(), 1, "含已废止 importMode 字段的 tables 应可解析");
        assert_eq!(manifest.tables[0].name, "sales");
    }

    /// TableNamespace serde 形态：camelCase（origin/derived/metrics）
    #[test]
    fn test_table_namespace_serde_camel_case() {
        assert_eq!(serde_json::to_string(&TableNamespace::Origin).expect("序列化"), r#""origin""#);
        assert_eq!(
            serde_json::to_string(&TableNamespace::Derived).expect("序列化"),
            r#""derived""#
        );
        assert_eq!(
            serde_json::to_string(&TableNamespace::Metrics).expect("序列化"),
            r#""metrics""#
        );
        let back: TableNamespace = serde_json::from_str(r#""metrics""#).expect("反序列化");
        assert_eq!(back, TableNamespace::Metrics);
    }

    /// OriginRef serde：tag = "type" 的带标签枚举形态（血缘 JSON 人可读、供 AI 消费）
    #[test]
    fn test_origin_ref_serde_tagged() {
        let file = OriginRef::File { path: "a.csv".into(), sheet: None };
        let json = serde_json::to_string(&file).expect("序列化");
        assert!(json.contains(r#""type":"file""#), "got: {json}");
        let back: OriginRef = serde_json::from_str(&json).expect("反序列化");
        assert_eq!(back, file);
    }
}

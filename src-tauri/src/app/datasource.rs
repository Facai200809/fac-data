// app/datasource.rs：数据源 IPC 桥接（ADR-011 步骤 08）。
// 职责：fac_open（.fac 就绪 + warehouse 注册 + manifest 对账）、fac_list_tables /
//       fac_import_file / fac_drop_table（表登记与导入删表 + manifest 同步）、
//       fac_preview_table（只读预览）、fac_add_connection / fac_list_connections /
//       fac_remove_connection（加密凭证注册表，本期仅注册不连接）。
// FacManager：进程级 workspace → 连接注册表缓存；warehouse 同步注册进 agent::data_gw
// （数据工具按 ctx.workspace 查找，agent_send 无需显式注入——等价注入机制）。
// 约束：本层零业务逻辑，只做校验、转发与 DTO 转换。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use tauri::State;

use crate::agent::data_gw;
use crate::app::CmdResult;
use crate::data;
use crate::data::fac::{TableEntry, TableNamespace};
use crate::shared::dto::datasource as dto;
use crate::shared::error::AppError;
use crate::store::db::Db;
use crate::store::service;

/// workspace 参数校验（相对路径拒绝）
fn workspace_of(path: &PathBuf) -> Result<PathBuf, AppError> {
    if !path.is_absolute() {
        return Err(AppError::InvalidPath(format!("workspace 路径必须为绝对路径: {}", path.display())));
    }
    Ok(path.clone())
}

/// ColumnType → 小写类型字符串（analysis 镜像口径）
fn column_type_name(ty: data::ColumnType) -> &'static str {
    match ty {
        data::ColumnType::Text => "text",
        data::ColumnType::Integer => "integer",
        data::ColumnType::Float => "float",
        data::ColumnType::Boolean => "boolean",
        data::ColumnType::DateTime => "datetime",
        data::ColumnType::Unknown => "unknown",
    }
}

/// TableEntry → TableDto（serde 借道序列化血缘与时间戳，避免 app 层手写格式）
fn table_to_dto(entry: &TableEntry) -> Result<dto::TableDto, AppError> {
    let origin = serde_json::to_value(&entry.origin)
        .map_err(|e| AppError::Internal(format!("血缘序列化失败: {e}")))?;
    let imported_at = serde_json::to_value(&entry.imported_at)
        .map_err(|e| AppError::Internal(format!("导入时间戳序列化失败: {e}")))?
        .as_str()
        .map(|s| s.to_string())
        .ok_or_else(|| AppError::Internal("导入时间戳序列化失败".into()))?;
    Ok(dto::TableDto {
        name: entry.name.clone(),
        namespace: entry.namespace.schema_name().to_string(),
        columns: entry
            .columns
            .iter()
            .map(|c| dto::ColumnSchemaDto {
                name: c.name.clone(),
                ty: column_type_name(c.ty).to_string(),
            })
            .collect(),
        row_count: entry.row_count,
        origin,
        imported_at,
    })
}

/// 进程级 FacManager：workspace → 连接注册表缓存（warehouse 经 agent::data_gw 注册表管理）
#[derive(Default)]
pub struct FacManager {
    registries: Mutex<HashMap<PathBuf, data::ConnectionRegistry>>,
}

impl FacManager {
    /// 取（或初始化）workspace 的连接注册表：盐从 store 读出派生密钥后解密入缓存
    async fn registry_for(&self, db: &Db, workspace: &PathBuf) -> Result<data::ConnectionRegistry, AppError> {
        if let Some(existing) = self
            .registries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(workspace)
        {
            return Ok(existing.clone());
        }
        let layout = data::locate(workspace)?;
        let salt = service::conf_kv::get_or_create_salt(&db.0).await?;
        let registry = data::ConnectionRegistry::load(&layout, &salt)?;
        self.registries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(workspace.clone(), registry.clone());
        Ok(registry)
    }
}

/// 项目数据目录开启（数据页首屏/agent 首次使用前调用；幂等）：
/// 1) ensure_skeleton（.fac 缺失即创建，具备则跳过）
/// 2) warehouse 打开（已注册则复用，避免重复建 actor）
/// 3) manifest 对账（db 为准：补登/移除/行数校正，有变更落盘）
/// 4) warehouse 注册进 agent::data_gw（数据工具按 workspace 查找）
/// 返回状态（表数/连接数）
#[tauri::command]
pub async fn fac_open(db: State<'_, Db>, manager: State<'_, FacManager>, workspace: PathBuf) -> CmdResult<dto::FacStatusDto> {
    let workspace = workspace_of(&workspace)?;
    let layout = data::ensure_skeleton(&workspace)?;
    let _ = manager.registry_for(&db, &workspace).await?;

    // warehouse 幂等复用（已在注册表中则不重建写 actor）
    let warehouse = match data_gw::warehouse_for(&workspace) {
        Some(existing) => existing,
        None => {
            let warehouse = data::Warehouse::open(&layout)?;
            data_gw::register_warehouse(&workspace, warehouse.clone());
            warehouse
        }
    };

    // manifest 对账（db 为准），有变更才落盘
    let mut manifest = data::read_manifest(&layout)?;
    let corrected = warehouse.reconcile(&manifest).await?;
    let changed = corrected.tables.len() != manifest.tables.len()
        || corrected.tables.iter().any(|t| {
            manifest
                .tables
                .iter()
                .find(|o| o.namespace == t.namespace && o.name == t.name)
                .map(|o| o.row_count != t.row_count)
                .unwrap_or(true)
        });
    if changed {
        tracing::info!(tables = corrected.tables.len(), "fac_open 对账发生变更，落盘 manifest");
        manifest = corrected;
        data::write_manifest(&layout, &manifest)?;
    }

    Ok(dto::FacStatusDto {
        tables: manifest.tables.len(),
        connections: manifest.connections.len(),
    })
}

/// 表列表（manifest 登记，含血缘与行数）
#[tauri::command]
pub async fn fac_list_tables(workspace: PathBuf) -> CmdResult<Vec<dto::TableDto>> {
    let workspace = workspace_of(&workspace)?;
    let manifest = data::read_manifest(&data::locate(&workspace)?)?;
    manifest
        .tables
        .iter()
        .map(table_to_dto)
        .collect::<Result<Vec<_>, _>>()
        .map_err(Into::into)
}

/// 数据源列表（manifest 登记条目；rowCount join manifest.tables 现算，表已失效回 None）
#[tauri::command]
pub async fn fac_list_datasources(workspace: PathBuf) -> CmdResult<Vec<dto::DataSourceDto>> {
    let workspace = workspace_of(&workspace)?;
    let manifest = data::read_manifest(&data::locate(&workspace)?)?;
    manifest
        .datasources
        .iter()
        .map(|d| {
            Ok(dto::DataSourceDto {
                id: d.id.clone(),
                name: d.name.clone(),
                alias: d.alias.clone(),
                source: d.source.clone(),
                namespace: d.namespace.schema_name().to_string(),
                table: d.table.clone(),
                row_count: manifest
                    .tables
                    .iter()
                    .find(|t| t.namespace == d.namespace && t.name == d.table)
                    .map(|t| t.row_count),
                updated_at: serde_json::to_value(&d.updated_at)
                    .map_err(|e| AppError::Internal(format!("更新时间序列化失败: {e}")))?
                    .as_str()
                    .map(|s| s.to_string())
                    .ok_or_else(|| AppError::Internal("更新时间序列化失败".into()))?,
            })
        })
        .collect()
}

/// 新建数据源（dialog 绝对路径或 workspace 相对路径）：
/// workspace 内文件原地引用，外部文件复制进 .fac/origin/ 留血缘副本；
/// 导入 + manifest 登记 + 数据源登记新建（表已存在报错，name/alias 可空由 data 层派生）
#[tauri::command]
pub async fn fac_import_file(
    workspace: PathBuf,
    path: PathBuf,
    sheet: Option<String>,
    name: Option<String>,
    alias: Option<String>,
) -> CmdResult<dto::ImportReportDto> {
    let workspace = workspace_of(&workspace)?;
    let layout = data::locate(&workspace)?;
    let warehouse = data_gw::warehouse_for(&workspace)
        .ok_or_else(|| AppError::Internal("项目数据目录未开启，请先调用 fac_open".into()))?;
    // 相对路径按 workspace 内路径校验解析（防穿越）；绝对路径直通
    let path = if path.is_absolute() { path } else { data::resolve(&workspace, &path.to_string_lossy())? };
    let report = data::import_and_register(
        &warehouse,
        &layout,
        data::ImportRequest {
            source: data::ImportSource::FilePath { path, sheet },
            name,
            alias,
        },
    )
    .await?;
    Ok(dto::ImportReportDto {
        table: report.table,
        namespace: report.namespace.schema_name().to_string(),
        row_count: report.row_count,
        datasource_id: report.datasource_id,
        columns: report
            .columns
            .iter()
            .map(|c| dto::ColumnSchemaDto {
                name: c.name.clone(),
                ty: column_type_name(c.ty).to_string(),
            })
            .collect(),
    })
}

/// 删表（物理 DROP + manifest 同步移除；origin 文件保留，可重新导入）
#[tauri::command]
pub async fn fac_drop_table(workspace: PathBuf, table: String, namespace: TableNamespace) -> CmdResult<()> {
    let workspace = workspace_of(&workspace)?;
    let layout = data::locate(&workspace)?;
    let warehouse = data_gw::warehouse_for(&workspace)
        .ok_or_else(|| AppError::Internal("项目数据目录未开启，请先调用 fac_open".into()))?;
    data::drop_table_and_register(&warehouse, &layout, namespace, &table).await
}

/// 更新数据源（重新导入语义，源文件由前端经文件对话框重新选定）：
/// 按登记 id 定位 → 用所选文件删除对应表并重建导入 → manifest 同步刷新
/// （tables 行数/列 + 登记条目 updated_at/source；id/name/alias 保留）
#[tauri::command]
pub async fn fac_update_datasource(workspace: PathBuf, id: String, path: PathBuf) -> CmdResult<()> {
    let workspace = workspace_of(&workspace)?;
    let layout = data::locate(&workspace)?;
    let warehouse = data_gw::warehouse_for(&workspace)
        .ok_or_else(|| AppError::Internal("项目数据目录未开启，请先调用 fac_open".into()))?;
    // 相对路径按 workspace 内路径校验解析（防穿越）；绝对路径直通（dialog 选定恒为绝对）
    let path = if path.is_absolute() { path } else { data::resolve(&workspace, &path.to_string_lossy())? };
    data::update_datasource_and_register(
        &warehouse,
        &layout,
        &id,
        data::ImportSource::FilePath { path, sheet: None },
    )
    .await?;
    Ok(())
}

/// 表预览（首屏快速预览：SELECT * 全列 + 小 LIMIT；与 agent sql_query 同一只读通道）
#[tauri::command]
pub async fn fac_preview_table(
    workspace: PathBuf,
    table: String,
    namespace: TableNamespace,
    limit: Option<usize>,
) -> CmdResult<dto::QueryTableDto> {
    let workspace = workspace_of(&workspace)?;
    let warehouse = data_gw::warehouse_for(&workspace)
        .ok_or_else(|| AppError::Internal("项目数据目录未开启，请先调用 fac_open".into()))?;
    let limit = limit.unwrap_or(20).clamp(1, data::READ_QUERY_MAX_ROWS);
    // 表名经注册校验 + 引用转义（防注入面）；namespace 为白名单枚举
    let manifest = data::read_manifest(&data::locate(&workspace)?)?;
    if !manifest
        .tables
        .iter()
        .any(|t| t.namespace == namespace && t.name == table)
    {
        return Err(AppError::NotFound(format!("表未登记: {}.{}", namespace.schema_name(), table)));
    }
    let sql = format!(
        "{} * {} {}.\"{}\" {} {}",
        "SELECT", "FROM", namespace.schema_name(), table.replace('"', "\"\""), "LIMIT", limit
    );
    let result = warehouse.read_query(&sql).await?;
    Ok(query_to_dto(result))
}

/// QueryTable → QueryTableDto（行 JSON 原样透传）
fn query_to_dto(result: data::QueryTable) -> dto::QueryTableDto {
    dto::QueryTableDto {
        columns: result
            .columns
            .iter()
            .map(|c| dto::ColumnSchemaDto {
                name: c.name.clone(),
                ty: column_type_name(c.ty).to_string(),
            })
            .collect(),
        rows: result.rows.into_iter().map(serde_json::Value::Object).collect(),
        total_matched: result.total_matched,
        truncated: result.truncated,
    }
}

/// 新增外部连接（密码现场加密落盘 + manifest 登记；本期仅注册不连接）
#[tauri::command]
pub async fn fac_add_connection(
    db: State<'_, Db>,
    manager: State<'_, FacManager>,
    workspace: PathBuf,
    input: dto::NewConnectionDto,
) -> CmdResult<dto::ConnectionDto> {
    let workspace = workspace_of(&workspace)?;
    let registry = manager.registry_for(&db, &workspace).await?;
    let mut manifest = data::read_manifest(&data::locate(&workspace)?)?;
    let summary = registry
        .add(
            &data::locate(&workspace)?,
            &mut manifest,
            data::NewConnection {
                kind: input.kind,
                host: input.host,
                port: input.port,
                database: input.database,
                user: input.user,
                secret: input.secret,
            },
        )
        .await?;
    Ok(dto::ConnectionDto {
        id: summary.id,
        kind: summary.kind,
        host: summary.host,
        port: summary.port,
        database: summary.database,
        user: summary.user,
        secret_state: summary.secret_state,
    })
}

/// 外部连接列表（脱敏：仅非敏感参数 + 凭证状态）
#[tauri::command]
pub async fn fac_list_connections(
    db: State<'_, Db>,
    manager: State<'_, FacManager>,
    workspace: PathBuf,
) -> CmdResult<Vec<dto::ConnectionDto>> {
    let workspace = workspace_of(&workspace)?;
    let registry = manager.registry_for(&db, &workspace).await?;
    Ok(registry
        .list()
        .await
        .into_iter()
        .map(|s| dto::ConnectionDto {
            id: s.id,
            kind: s.kind,
            host: s.host,
            port: s.port,
            database: s.database,
            user: s.user,
            secret_state: s.secret_state,
        })
        .collect())
}

/// 删除外部连接（密文文件 + manifest 同步移除）
#[tauri::command]
pub async fn fac_remove_connection(
    db: State<'_, Db>,
    manager: State<'_, FacManager>,
    workspace: PathBuf,
    id: String,
) -> CmdResult<()> {
    let workspace = workspace_of(&workspace)?;
    let registry = manager.registry_for(&db, &workspace).await?;
    let mut manifest = data::read_manifest(&data::locate(&workspace)?)?;
    registry.remove(&data::locate(&workspace)?, &mut manifest, &id).await
}

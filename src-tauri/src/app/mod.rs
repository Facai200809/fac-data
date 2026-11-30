// app 模块：Tauri 入口 + IPC command 层（前后端唯一桥接点）
// 职责：注册所有 tauri command，把前端 IPC 请求转发给 agent / data / analysis / store / ext
// 约束：本模块可依赖所有其他模块；业务逻辑不写在这里，只做转发、校验与 DTO 转换

pub mod agent;
pub mod artifact;
pub mod datasource;

use tauri::State;

use crate::shared::dto::chat as dto;
use crate::shared::error::AppError;
use crate::store::db::Db;
use crate::store::service;

/// command 出参统一错误类型（AppError 已 Serialize，可直接作为 command Err）
pub(crate) type CmdResult<T> = Result<T, AppError>;

// ---- 项目 ----

/// 项目列表
#[tauri::command]
pub async fn project_list(db: State<'_, Db>) -> CmdResult<Vec<dto::ProjectDto>> {
    service::project::list(&db.0).await
}

/// 创建项目：校验 workspace 路径存在 → 初始化 `.fac` 数据骨架（含 outputs 产物目录，
/// data::ensure_skeleton 幂等）→ 落库。workspace 副作用归 app 层，store 保持"只管库"。
#[tauri::command]
pub async fn project_create(db: State<'_, Db>, input: dto::CreateProjectInput) -> CmdResult<dto::ProjectDto> {
    let workspace = std::path::PathBuf::from(input.path.trim());
    if !workspace.is_absolute() {
        return Err(AppError::InvalidPath(format!("workspace 路径必须为绝对路径: {}", input.path)));
    }
    if !workspace.is_dir() {
        return Err(AppError::InvalidPath(format!("workspace 路径不存在: {}", input.path)));
    }
    crate::data::ensure_skeleton(&workspace)?;
    service::project::create(&db.0, input).await
}

/// 项目改名
#[tauri::command]
pub async fn project_update(db: State<'_, Db>, input: dto::UpdateProjectInput) -> CmdResult<dto::ProjectDto> {
    service::project::update(&db.0, input).await
}

/// 删除项目（级联删除会话与消息）
#[tauri::command]
pub async fn project_delete(db: State<'_, Db>, id: String) -> CmdResult<()> {
    service::project::delete(&db.0, &id).await
}

// ---- 会话 ----

/// 指定项目下的会话列表
#[tauri::command]
pub async fn conversation_list(db: State<'_, Db>, project_id: String) -> CmdResult<Vec<dto::ConversationDto>> {
    service::conversation::list_by_project(&db.0, &project_id).await
}

/// 创建会话
#[tauri::command]
pub async fn conversation_create(db: State<'_, Db>, input: dto::CreateConversationInput) -> CmdResult<dto::ConversationDto> {
    service::conversation::create(&db.0, input).await
}

/// 删除会话（级联删除消息）
#[tauri::command]
pub async fn conversation_delete(db: State<'_, Db>, id: String) -> CmdResult<()> {
    service::conversation::delete(&db.0, &id).await
}

// ---- 消息 ----

/// 分页拉取消息（conversation 变更时前端按 before_seq 游标向上翻页）
#[tauri::command]
pub async fn message_list(db: State<'_, Db>, input: dto::ListMessagesInput) -> CmdResult<Vec<dto::MessageDto>> {
    service::message::list_page(&db.0, input).await
}

/// 追加一条用户消息并落库（assistant/tool 由 master loop 旁路写入，ADR-008 计划覆盖）
#[tauri::command]
pub async fn message_append(db: State<'_, Db>, input: dto::AppendMessageInput) -> CmdResult<dto::MessageDto> {
    service::message::append_user_message(&db.0, &input.conversation_id, &input.content).await
}

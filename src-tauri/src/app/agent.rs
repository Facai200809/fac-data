// app/agent.rs：智能体循环 IPC 桥接（ADR-008 步骤 08）。
// 职责：agent_send（落库用户消息 → 后台 spawn run_loop → 立即返回）、agent_cancel
//       （触发取消令牌）、llm_config_get / llm_config_save；事件经 tauri::Emitter 推送
//       agent://event/{conversation_id}；LoopManager 管理会话级运行态与取消令牌。
// 约束：本层零循环逻辑，只做校验、转发与 DTO 组装。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use tauri::{AppHandle, Emitter, Manager, State};
use tokio_util::sync::CancellationToken;

use crate::agent::{LoopDeps, LoopRequest, run_loop};
use crate::app::CmdResult;
use crate::shared::dto::react_loop as dto;
use crate::shared::error::AppError;
use crate::store::db::Db;
use crate::store::service;

/// 循环事件主题前缀：按会话隔离（多会话并行运行的事件互不串扰）
const EVENT_TOPIC_PREFIX: &str = "agent://event/";

/// 会话级运行态：conversation_id → 取消令牌（同一会话同时至多一个循环）。
/// Mutex 用 std 不用 tokio：register/unregister 是瞬时字典操作，锁内不 await。
/// 内部 Arc 共享字典，Clone 廉价（spawn 任务持克隆句柄做终态清理）。
#[derive(Clone, Default)]
pub struct LoopManager {
    running: Arc<Mutex<HashMap<String, CancellationToken>>>,
}

impl LoopManager {
    /// 注册新循环；目标会话已在运行 → Err(AppError::AgentBusy(conversation_id))
    fn register(&self, conversation_id: &str) -> Result<CancellationToken, AppError> {
        let mut running = self.lock();
        if running.contains_key(conversation_id) {
            return Err(AppError::AgentBusy(conversation_id.to_string()));
        }
        let token = CancellationToken::new();
        running.insert(conversation_id.to_string(), token.clone());
        Ok(token)
    }

    /// 循环结束（任何终态）后移除令牌
    fn unregister(&self, conversation_id: &str) {
        self.lock().remove(conversation_id);
    }

    /// 取令牌（agent_cancel 用）；无运行中循环 → None
    fn token_of(&self, conversation_id: &str) -> Option<CancellationToken> {
        self.lock().get(conversation_id).cloned()
    }

    /// 加锁（解毒恢复而非 panic：锁中毒时沿用守卫持有的字典继续工作，
    /// 避免单次 panic 波及整个 app 进程）
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, CancellationToken>> {
        self.running.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// register / token_of / unregister 生命周期：未注册取不到令牌，注册后可取，终态清理后取不到
    #[test]
    fn test_register_token_unregister_lifecycle() {
        let manager = LoopManager::default();
        assert!(manager.token_of("c1").is_none(), "未注册会话无令牌");

        manager.register("c1").expect("注册");
        assert!(manager.token_of("c1").is_some());

        manager.unregister("c1");
        assert!(manager.token_of("c1").is_none(), "终态清理后无令牌");
    }

    /// 同一会话重复发送 → AgentBusy 且不覆盖已有令牌（首个令牌仍可取出）
    #[test]
    fn test_register_rejects_duplicate_conversation() {
        let manager = LoopManager::default();
        manager.register("c1").expect("首次注册");
        let err = manager.register("c1").expect_err("重复注册应报错");
        assert!(matches!(err, AppError::AgentBusy(_)));
        assert!(manager.token_of("c1").is_some(), "重复注册不清理已有令牌");
        // 不同会话互不影响
        assert!(manager.register("c2").is_ok());
    }
}

/// 发送用户消息并启动循环（异步后台执行，过程与结果经事件流回传）：
/// 1) 校验会话存在并定位所属项目 workspace（NotFound）
/// 2) LoopManager::register（重复发送 → AgentBusy，且不产生第二条用户消息）
/// 3) 落库用户消息
/// 4) tauri::async_runtime::spawn(run_loop)：State<Db> 不能移入 spawn 任务——
///    spawn 前克隆连接（DatabaseConnection 内部 Arc 连接池，Clone 廉价）；
///    事件出口闭包接 Tauri Emitter；任务结束时 unregister 保证令牌不泄漏
/// 5) 返回 AgentSendOutput（循环已在后台启动，长任务走事件流不阻塞 IPC）
#[tauri::command]
pub async fn agent_send(
    db: State<'_, Db>,
    manager: State<'_, LoopManager>,
    app: AppHandle,
    input: dto::AgentSendInput,
) -> CmdResult<dto::AgentSendOutput> {
    let conv = service::conversation::get(&db.0, &input.conversation_id).await?;
    let project = service::project::get(&db.0, &conv.project_id).await?;
    let token = manager.register(&input.conversation_id)?;

    // register 成功才算占用：落库失败时须回滚占用
    let user_message = match service::message::append_user_message(&db.0, &input.conversation_id, &input.text).await {
        Ok(msg) => msg,
        Err(e) => {
            manager.unregister(&input.conversation_id);
            return Err(e);
        }
    };

    // 沙箱运行时根目录：应用数据目录下的 py-runtime（py venv 挂其下，跨项目共享）；
    // 必须在 app 移入 emit 闭包前解析
    let runtime_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| AppError::Io(format!("无法定位应用数据目录: {e}")))?
        .join("py-runtime");

    let deps = LoopDeps {
        db: db.inner().0.as_ref().clone(),
        emit: Arc::new(move |event: dto::AgentEvent| {
            // Emitter 推送无 Result 语义，闭包失败不影响循环
            let _ = app.emit(&format!("{EVENT_TOPIC_PREFIX}{}", event.conversation_id()), event);
        }),
        cancel: token,
    };
    // 自动命名所需资源：run_loop / deps 被移入任务，提前克隆（emit 为 Arc，克隆廉价）
    let title_model_id = input.model_id.clone();
    let title_db = db.inner().0.as_ref().clone();
    let title_emit = deps.emit.clone();
    let req = LoopRequest {
        conversation_id: input.conversation_id.clone(),
        scene: input.scene,
        model_id: input.model_id,
        workspace: PathBuf::from(project.path),
        runtime_dir,
    };
    let manager_inner = manager.inner().clone();
    let conversation_id = input.conversation_id.clone();
    tauri::async_runtime::spawn(async move {
        // 循环内部已保证所有路径（含 Err）以 LoopFinished 收尾；此处只做令牌清理
        let _ = run_loop(req, deps).await;
        manager_inner.unregister(&conversation_id);
        // 首轮完整轮结束自动命名（旁路：失败仅告警）：标题仍为默认值时才执行，
        // 命名成功经 ConversationRenamed 事件广播到前端侧边栏
        crate::agent::title::auto_title(&title_db, &title_emit, &conversation_id, title_model_id.as_deref())
            .await;
    });

    Ok(dto::AgentSendOutput {
        conversation_id: input.conversation_id,
        user_message,
    })
}

/// 取消进行中的循环：令牌 cancel() 即返回（循环在取消边界自行收尾落库并发 LoopFinished）；
/// 无运行中循环 → NotFound("会话无进行中的任务")。信号式返回，不等终态。
#[tauri::command]
pub async fn agent_cancel(manager: State<'_, LoopManager>, conversation_id: String) -> CmdResult<()> {
    let token = manager
        .token_of(&conversation_id)
        .ok_or_else(|| AppError::NotFound(format!("会话无进行中的任务: {conversation_id}")))?;
    token.cancel();
    Ok(())
}

/// 读取循环有效配置（默认模型 + 所属服务商组装；无默认返回出厂默认）
#[tauri::command]
pub async fn llm_config_get(db: State<'_, Db>) -> CmdResult<dto::LlmConfigDto> {
    service::config::get(&db.0, None).await
}

/// 服务商列表（conf_provider 全量）
#[tauri::command]
pub async fn conf_provider_list(db: State<'_, Db>) -> CmdResult<Vec<dto::ProviderDto>> {
    service::provider::list(&db.0).await
}

/// 保存服务商（id = None 新建 / Some 更新；校验失败 InvalidArgs）
#[tauri::command]
pub async fn conf_provider_save(
    db: State<'_, Db>,
    input: dto::ConfProviderInput,
) -> CmdResult<dto::ProviderDto> {
    service::provider::save(&db.0, input).await
}

/// 删除服务商（其下模型行级联删除）
#[tauri::command]
pub async fn conf_provider_delete(db: State<'_, Db>, id: String) -> CmdResult<()> {
    service::provider::delete(&db.0, &id).await
}

/// 模型列表（conf_model 全量，按更新时间倒序）
#[tauri::command]
pub async fn conf_model_list(db: State<'_, Db>) -> CmdResult<Vec<dto::ModelDto>> {
    service::model::list(&db.0).await
}

/// 保存模型（id = None 新建 / Some 更新；provider 必须存在）
#[tauri::command]
pub async fn conf_model_save(db: State<'_, Db>, input: dto::ConfModelInput) -> CmdResult<dto::ModelDto> {
    service::model::save(&db.0, input).await
}

/// 删除模型
#[tauri::command]
pub async fn conf_model_delete(db: State<'_, Db>, id: String) -> CmdResult<()> {
    service::model::delete(&db.0, &id).await
}

/// 设为默认模型（单选；prompt bar 未指定模型时的兜底配置）
#[tauri::command]
pub async fn conf_model_set_default(db: State<'_, Db>, id: String) -> CmdResult<()> {
    service::model::set_default(&db.0, &id).await
}

/// 拉取服务商可用模型列表（设置页"获取可用模型"勾选用；升序去重返回）。
/// model_hint 仅用于适配器/默认端点解析；base_url / api_key 用表单当前值直通。
#[tauri::command]
pub async fn llm_models_list(input: dto::LlmModelsListInput) -> CmdResult<Vec<String>> {
    let provider = crate::agent::provider::LoopProvider::new()?;
    provider
        .list_model_names(&input.model_hint, input.base_url.as_deref(), input.api_key.as_deref())
        .await
}

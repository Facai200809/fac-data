// fac-data 库入口：模块声明 + Tauri Builder
// selfcheck:ignore-unwrap —— Tauri 入口惯用法：应用启动失败时 panic 是唯一合理行为
// selfcheck:ignore-coverage —— 模块登记与 Builder 装配代码，无可测业务逻辑
pub mod agent;
pub mod analysis;
pub mod app;
pub mod data;
pub mod ext;
pub mod shared;
pub mod store;

use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            // 阻塞等待一次性初始化（启动期）：建库 + 迁移 + 注入全局连接
            let app_data_dir = app.path().app_data_dir()?;
            let db = tauri::async_runtime::block_on(store::init(&app_data_dir))?;
            app.manage(db);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app::project_list,
            app::project_create,
            app::project_update,
            app::project_delete,
            app::conversation_list,
            app::conversation_create,
            app::conversation_delete,
            app::message_list,
            app::message_append,
            app::agent::agent_send,
            app::agent::agent_cancel,
            app::agent::llm_config_get,
            app::agent::conf_provider_list,
            app::agent::conf_provider_save,
            app::agent::conf_provider_delete,
            app::agent::conf_model_list,
            app::agent::conf_model_save,
            app::agent::conf_model_delete,
            app::agent::conf_model_set_default,
            app::agent::llm_models_list,
            app::artifact::artifact_read,
            app::datasource::fac_open,
            app::datasource::fac_list_tables,
            app::datasource::fac_list_datasources,
            app::datasource::fac_import_file,
            app::datasource::fac_drop_table,
            app::datasource::fac_update_datasource,
            app::datasource::fac_preview_table,
            app::datasource::fac_add_connection,
            app::datasource::fac_list_connections,
            app::datasource::fac_remove_connection,
        ])
        .manage(app::agent::LoopManager::default())
        .manage(app::datasource::FacManager::default())
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

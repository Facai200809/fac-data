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

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

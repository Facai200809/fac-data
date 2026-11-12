// fac-data 库入口：模块声明 + Tauri Builder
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
        .plugin(tauri_plugin_opener::init())
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

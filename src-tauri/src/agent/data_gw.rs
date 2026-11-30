// agent/data_gw.rs：agent 侧 DuckDB 网关注入点（ADR-011 步骤 07 等价注入机制）。
// shared::ToolContext 不能引用 data 类型（shared 是叶子模块，红线），故 warehouse 句柄
// 经本模块级注册表注入：app 层项目打开（fac_open）时注册，数据工具执行时按
// ctx.workspace 查找；项目关闭/切换时移除。agent → data 依赖方向合法（架构白名单）。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};

use crate::data::Warehouse;

static WAREHOUSES: OnceLock<RwLock<HashMap<PathBuf, Arc<Warehouse>>>> = OnceLock::new();

fn map() -> &'static RwLock<HashMap<PathBuf, Arc<Warehouse>>> {
    WAREHOUSES.get_or_init(Default::default)
}

/// 注册（或替换）workspace 对应的 warehouse 句柄（app 层 FacManager 调用）
pub fn register_warehouse(workspace: &Path, warehouse: Arc<Warehouse>) {
    let mut guard = map()
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    guard.insert(workspace.to_path_buf(), warehouse);
}

/// 按 workspace 取句柄（数据工具执行时调用）；未注册（.fac 未就绪）→ None
pub(crate) fn warehouse_for(workspace: &Path) -> Option<Arc<Warehouse>> {
    map()
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(workspace)
        .cloned()
}

/// 移除（项目关闭/切换时 app 层调用；移除前调用方负责 shutdown）
pub fn remove_warehouse(workspace: &Path) {
    let mut guard = map()
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    guard.remove(workspace);
}

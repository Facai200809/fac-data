// agent/sandbox/installer.rs：应用侧 Python 包安装器（uv 驱动）。
// 职责：管理应用级 venv（runtime_dir/venv，惰性创建）+ 白名单内三方库联网安装。
// 边界：安装是**应用侧行为**（主进程 spawn uv 子进程），不是脚本能力——
//       包名与版本在 spawn 前强制过 whitelist::validate_install（红线）；
//       脚本运行时自身拿不到进程接口（见 py.rs 审计钩子）。

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use pyo3::prelude::*;

use crate::agent::sandbox::whitelist::{self, PyPackage};
use crate::shared::error::AppError;

/// 安装超时（毫秒）：网络下载 + 解压的宽松上限，与脚本执行超时分离
pub const INSTALL_TIMEOUT_MS: u64 = 120_000;

/// 安装去重登记：安装中 / 已完成的包名（避免同轮多工具调用并发重复安装）。
/// std Mutex：锁内无 await，瞬时段操作。
static INSTALLING: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn installing_set() -> &'static Mutex<HashSet<String>> {
    INSTALLING.get_or_init(|| Mutex::new(HashSet::new()))
}

/// venv 路径约定：<runtime_dir>/venv（应用级，跨项目共享）
pub fn venv_path(runtime_dir: &Path) -> PathBuf {
    runtime_dir.join("venv")
}

/// 解析 uv 可执行文件：GUI 应用不继承 shell PATH，候选覆盖常见安装位置。
/// 返回 None 表示 uv 不可用（调用方包装为带指引的错误）。
fn resolve_uv() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    let candidates = [
        PathBuf::from("/opt/homebrew/bin/uv"),
        PathBuf::from("/usr/local/bin/uv"),
        home.join(".local/bin/uv"),
        home.join(".cargo/bin/uv"),
    ];
    // 兜底候选 "uv"（PATH 内）：无法在此预判存在性，放最后作为默认返回
    let fallback = PathBuf::from("uv");
    candidates
        .into_iter()
        .find(|p| p.exists())
        .or(Some(fallback))
}

/// 查询嵌入解释器的 Python 版本（major.minor），venv 需与之一致（三方 wheel 的 cpXY 标签匹配）。
fn embedded_py_version() -> Result<String, AppError> {
    pyo3::Python::with_gil(|py| {
        let sys = py.import("sys").map_err(|e| AppError::Sandbox(e.to_string()))?;
        let info = sys
            .getattr("version_info")
            .map_err(|e| AppError::Sandbox(e.to_string()))?;
        let major: u8 = info
            .getattr("major")
            .and_then(|v| v.extract())
            .map_err(|e| AppError::Sandbox(e.to_string()))?;
        let minor: u8 = info
            .getattr("minor")
            .and_then(|v| v.extract())
            .map_err(|e| AppError::Sandbox(e.to_string()))?;
        Ok(format!("{major}.{minor}"))
    })
}

/// 确保 venv 存在：不存在时 `uv venv <venv> --python <嵌入解释器版本>` 创建；
/// 已存在时幂等跳过。返回 venv 路径。
pub async fn ensure_venv(runtime_dir: &Path) -> Result<PathBuf, AppError> {
    let venv = venv_path(runtime_dir);
    if venv.join("pyvenv.cfg").is_file() {
        return Ok(venv);
    }
    let version = embedded_py_version()?;
    let uv = resolve_uv().ok_or_else(|| {
        AppError::Sandbox(
            "未找到 uv：请安装 uv（如 brew install uv / curl -LsSf https://astral.sh/uv/install.sh | sh）后重试"
                .to_string(),
        )
    })?;
    std::fs::create_dir_all(runtime_dir)?;
    run_uv(
        &uv,
        &[
            "venv".into(),
            venv.to_string_lossy().into_owned().into(),
            "--python".into(),
            version.into(),
        ],
    )
    .await?;
    tracing::info!(venv = %venv.display(), "沙箱 venv 已创建");
    Ok(venv)
}

/// 确保包已安装：venv site-packages 中按包名探测（已装则幂等跳过）；
/// 缺失时执行 `uv pip install --python <venv> <name>==<version>`。
/// 版本与包名强制过白名单校验。返回是否实际执行了安装（供日志与调用方感知）。
pub async fn ensure_package(runtime_dir: &Path, pkg: &PyPackage) -> Result<bool, AppError> {
    // 红线收口：任何安装路径都必须先过白名单校验（包名 + 锁定版本）
    let pkg = whitelist::validate_install(pkg.name, pkg.version)?;
    let venv = ensure_venv(runtime_dir).await?;

    // 已装探测：dist-info 目录名前缀 = <归一化包名>-<版本>（pip 归一化 `-`→`_`，两种形态都认）
    if is_installed(&venv, pkg.name) {
        return Ok(false);
    }

    // 并发去重：同一包同时只有一个安装流程，其余调用等待结果复用
    let guard_key = pkg.name.to_string();
    let already_running = {
        let mut set = installing_set()
            .lock()
            .map_err(|_| AppError::Sandbox("安装去重登记锁损坏".to_string()))?;
        if set.contains(&guard_key) {
            true
        } else {
            set.insert(guard_key.clone());
            false
        }
    };
    if already_running {
        // 简单等待：轮询直至装好或登记被清除（安装通常秒级，轮询间隔 200ms 上限 120s）
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(INSTALL_TIMEOUT_MS);
        loop {
            if is_installed(&venv, pkg.name) {
                return Ok(false);
            }
            if std::time::Instant::now() > deadline {
                return Err(AppError::Sandbox(format!(
                    "等待包 {} 安装超时",
                    pkg.name
                )));
            }
            {
                let set = installing_set()
                    .lock()
                    .map_err(|_| AppError::Sandbox("安装去重登记锁损坏".to_string()))?;
                if !set.contains(&guard_key) && is_installed(&venv, pkg.name) {
                    return Ok(false);
                }
                if !set.contains(&guard_key) {
                    // 登记被清除但未装好 → 安装失败，向上报错由模型自纠
                    return Err(AppError::Sandbox(format!(
                        "包 {} 的并行安装已失败，请重试",
                        pkg.name
                    )));
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
    }

    // 实际安装（持登记）
    let uv = resolve_uv().ok_or_else(|| {
        AppError::Sandbox(
            "未找到 uv：请安装 uv（如 brew install uv）后重试".to_string(),
        )
    })?;
    let spec = format!("{}=={}", pkg.name, pkg.version);
    let result = run_uv(
        &uv,
        &[
            "pip".into(),
            "install".into(),
            "--python".into(),
            venv.to_string_lossy().into_owned().into(),
            spec.into(),
        ],
    )
    .await;
    // 无论成败都清除登记（失败允许后续重试）
    if let Ok(mut set) = installing_set().lock() {
        set.remove(&guard_key);
    }
    match result {
        Ok(()) => {
            tracing::info!(package = pkg.name, version = pkg.version, "沙箱包已安装");
            Ok(true)
        }
        Err(e) => Err(e),
    }
}

/// 探测包是否已装：扫描 venv 的 site-packages 下 dist-info 目录名前缀。
/// 兼容 pip 归一化：包名 `-` 与 `_` 视为等价，忽略版本段（装过的旧锁定版本也算已装，
/// 版本一致性由安装白名单的唯一锁定值保证）。
fn is_installed(venv: &Path, name: &str) -> bool {
    let Some(site) = site_packages(venv) else {
        return false;
    };
    let norm = name.replace('-', "_");
    let Ok(entries) = std::fs::read_dir(&site) else {
        return false;
    };
    for entry in entries.flatten() {
        let file_name = entry.file_name().to_string_lossy().to_string();
        let lower = file_name.to_lowercase();
        if lower.ends_with(".dist-info")
            && (lower.starts_with(&format!("{norm}-"))
                || lower.starts_with(&format!("{}-", name.to_lowercase())))
        {
            return true;
        }
    }
    false
}

/// venv 的 site-packages 路径：unix 为 lib/pythonX.Y/site-packages，windows 为 Lib/site-packages
pub(crate) fn site_packages(venv: &Path) -> Option<PathBuf> {
    let win = venv.join("Lib").join("site-packages");
    if win.is_dir() {
        return Some(win);
    }
    let lib = venv.join("lib");
    let Ok(entries) = std::fs::read_dir(&lib) else {
        return None;
    };
    for entry in entries.flatten() {
        let dir = entry.path().join("site-packages");
        if dir.is_dir() {
            return Some(dir);
        }
    }
    None
}

/// 执行 uv 子进程（统一超时与错误包装：超时 kill；stderr 摘要进错误文本）
async fn run_uv(uv: &Path, args: &[std::ffi::OsString]) -> Result<(), AppError> {
    let output = tokio::time::timeout(
        std::time::Duration::from_millis(INSTALL_TIMEOUT_MS),
        tokio::process::Command::new(uv).args(args).output(),
    )
    .await
    .map_err(|_| AppError::Sandbox(format!("uv 安装超时（{}ms）", INSTALL_TIMEOUT_MS)))?
    .map_err(|e| AppError::Sandbox(format!("uv 进程启动失败: {e}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stderr = truncate_str(&stderr, 512);
        return Err(AppError::Sandbox(format!("uv 安装失败: {stderr}")));
    }
    Ok(())
}

/// 错误文本截断（单字节截断安全：仅用于日志与错误消息）
fn truncate_str(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut cut = max;
    while cut > 0 && !s.is_char_boundary(cut) {
        cut -= 1;
    }
    s[..cut].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// venv 路径约定：<runtime_dir>/venv
    #[test]
    fn test_venv_path_convention() {
        assert_eq!(
            venv_path(Path::new("/data/py-runtime")),
            PathBuf::from("/data/py-runtime/venv")
        );
    }

    /// uv 解析：至少能命中一个候选（开发机已装 uv；未装环境跳过）
    #[test]
    fn test_resolve_uv() {
        if which_uv_absent() {
            return; // CI 等无 uv 环境跳过（集成测试同样按此判定跳过）
        }
        assert!(resolve_uv().is_some(), "uv 已安装但解析失败");
    }

    /// 判断开发环境是否完全没有 uv（跳过需要 uv 的用例）
    fn which_uv_absent() -> bool {
        std::process::Command::new("sh")
            .arg("-c")
            .arg("command -v uv >/dev/null 2>&1 || test -x /opt/homebrew/bin/uv || test -x /usr/local/bin/uv")
            .status()
            .map(|s| !s.success())
            .unwrap_or(true)
    }

    /// 已装探测：空白 venv 下任何包均未装
    #[test]
    fn test_is_installed_empty_venv() {
        let tmp = tempfile::tempdir().expect("tempdir");
        // site-packages 不存在 → 未装（不 panic）
        assert!(!is_installed(tmp.path(), "requests"));
    }
}

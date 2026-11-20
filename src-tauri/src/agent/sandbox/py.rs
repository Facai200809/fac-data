// agent/sandbox/py.rs：CPython 嵌入式沙箱（pyo3 封装，ADR-007 修订版安全模型）。
// 职责：审计钩子（进程事件硬拒 + 文件事件路径收口，策略来自 whitelist.rs）、
//       trace 软中断超时（pyo3 原案已知代价：C 扩展调用窗口内无法打断，外层
//       tokio timeout 兜底保证调用方不无限等待）、stdout 捕获、result 变量 JSON 化。
// 网络**不限制**（用户决策）：socket/urllib 等网络模块全量可导入、连接放行。
// 路径语义：执行期间进程 CWD 切到 workspace（Rust 侧 set_current_dir，不触发审计事件），
//       脚本相对路径即 workspace 相对路径；执行结束恢复原 CWD。
//       残余风险（已在计划登记）：脚本超时后若卡死在 C 扩展调用，CWD 恢复延迟到 GIL 释放。

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use pyo3::exceptions::{PyPermissionError, PyTimeoutError};
use pyo3::prelude::*;
use pyo3::types::{PyAny, PyBool, PyDict, PyFloat, PyInt, PyList, PyString, PyTuple};

use crate::agent::sandbox::whitelist;
use crate::agent::sandbox::{PY_TIMEOUT_MS, truncate_output};
use crate::shared::error::AppError;

/// Python 脚本执行结果
#[derive(Debug)]
pub struct PyScriptResult {
    /// stdout 捕获输出（截断至 OUTPUT_MAX_BYTES）
    pub stdout: String,
    /// 脚本若定义了顶层变量 `result`，则 JSON 序列化返回；未定义时为 None
    /// （无法 JSON 化的对象降级为其 repr 字符串）
    pub result: Option<serde_json::Value>,
}

/// 单次脚本运行的路径收口基准（线程局部：审计回调发生在发起文件操作的线程上，
/// 每脚本一线程 → 线程局部天然隔离并发脚本；其他线程 None → 放行非沙箱用途）。
struct RunScope {
    /// workspace（已 canonicalize）
    canonical_ws: PathBuf,
    /// 库只读根（stdlib / platstdlib / venv site-packages，已 canonicalize）：
    /// "open"/读类事件命中即放行——支撑 import 加载 stdlib 与三方库源码
    read_roots: Vec<PathBuf>,
    /// venv site-packages（已 canonicalize）：唯一放行的 site-packages 子树
    /// （pyenv 等发行版的 site-packages 位于 stdlib 根下，须显式排除）
    venv_site: Option<PathBuf>,
}

thread_local! {
    static RUN_SCOPE: RefCell<Option<RunScope>> = const { RefCell::new(None) };
}

/// 库只读根（进程级缓存）：嵌入解释器的 stdlib 目录（sysconfig stdlib/platstdlib）。
/// venv site-packages 随调用动态加入。**不含**用户/系统 site-packages——
/// sys.path 收敛后外部已装包不可见，第三方包只能经白名单安装进入 venv（治理闭环）。
fn static_lib_roots(py: Python<'_>) -> Result<Vec<PathBuf>, AppError> {
    static CACHE: OnceLock<Vec<PathBuf>> = OnceLock::new();
    if let Some(roots) = CACHE.get() {
        return Ok(roots.clone());
    }
    let sysconfig = py
        .import("sysconfig")
        .map_err(py_err_to_sandbox)?;
    let paths = sysconfig
        .call_method0("get_paths")
        .map_err(py_err_to_sandbox)?;
    let mut roots = Vec::new();
    for key in ["stdlib", "platstdlib"] {
        let resolved = paths
            .get_item(key)
            .ok()
            .and_then(|p| p.extract::<String>().ok())
            .and_then(|s| PathBuf::from(s).canonicalize().ok());
        if let Some(c) = resolved {
            roots.push(c);
        }
    }
    let _ = CACHE.set(roots.clone());
    Ok(roots)
}

/// 沙箱审计钩子（PEP 578）：Rust 实现（策略与路径判定单一事实源在 whitelist.rs）。
/// 进程类事件 → raise PermissionError；文件类事件 → 路径收口判定，越界 raise；
/// 其余事件（含网络、open_code）放行。注册一次不可移除。
#[pyclass]
struct AuditHook;

#[pymethods]
impl AuditHook {
    /// 审计回调：event 为事件名，args 为事件参数元组
    fn __call__(&self, event: &str, args: &Bound<'_, PyTuple>) -> PyResult<()> {
        // 进程事件：硬拒（ctypes 动态装载一并拦，堵 libc system() 绕行）
        if whitelist::PROCESS_BLOCK_EVENTS.contains(&event) {
            return Err(PyPermissionError::new_err(format!(
                "脚本禁止执行进程操作: {event}"
            )));
        }
        // 文件事件：路径收口。无运行中脚本（本线程 scope 为 None）时放行
        let Some(idxs) = whitelist::file_event_paths(event) else {
            return Ok(());
        };
        // 读类事件（列目录 / 读链接 / import 源码加载）：与 open 读模式同级，
        // 库只读根内放行（import 机制靠 listdir 发现子模块、open_code 加载源码）
        const READ_EVENTS: &[&str] = &["os.listdir", "os.scandir", "os.readlink", "open_code"];
        let is_read_event = READ_EVENTS.contains(&event);
        RUN_SCOPE.with(|cell| {
            let borrow = cell.borrow();
            let Some(scope) = borrow.as_ref() else {
                return Ok(());
            };
            for &idx in idxs {
                let item = match args.get_item(idx) {
                    Ok(v) => v,
                    Err(_) => break,
                };
                // 仅支持字符串路径；int fd / None / bytes 等形态无法证明在 workspace 内，一律拒
                let Ok(path) = item.extract::<String>() else {
                    return Err(PyPermissionError::new_err(format!(
                        "脚本文件访问路径形态不支持（仅允许字符串路径）: {event}"
                    )));
                };
                // 库只读根放行面：open 读模式 + 读类事件（import 加载 stdlib/三方库源码、
                // 列目录发现子模块）。写类事件（rename/mkdir/remove 等）无此豁免。
                // site-packages 子树仅放行 venv（pyenv 等的 site-packages 在 stdlib 根下，
                // 不排除会让系统已装包绕过白名单治理）。
                let in_read_root = scope.read_roots.iter().any(|r| path_under_root(&path, r));
                let under_site = Path::new(&path)
                    .components()
                    .any(|c| c.as_os_str().to_string_lossy().eq_ignore_ascii_case("site-packages"));
                let lib_allowed = if under_site {
                    scope
                        .venv_site
                        .as_ref()
                        .map(|v| path_under_root(&path, v))
                        .unwrap_or(false)
                } else {
                    in_read_root
                };
                let exempt = if event == "open" {
                    let is_write = args
                        .get_item(1)
                        .ok()
                        .and_then(|m| m.extract::<String>().ok())
                        .map(|m| m.contains(['w', 'a', 'x', '+']))
                        .unwrap_or(true);
                    !is_write && lib_allowed
                } else if is_read_event {
                    lib_allowed
                } else {
                    false
                };
                if exempt {
                    continue;
                }
                if !whitelist::is_path_allowed_canonical(&path, &scope.canonical_ws) {
                    return Err(PyPermissionError::new_err(format!(
                        "脚本文件访问越出项目路径: {path}"
                    )));
                }
            }
            Ok(())
        })
    }
}

/// 路径是否落在已 canonicalize 的根下（已存在路径解析软链后判定；不存在路径按字面段判定）
fn path_under_root(path: &str, canonical_root: &Path) -> bool {
    let raw = Path::new(path);
    let abs = if raw.is_absolute() {
        raw.to_path_buf()
    } else {
        // 此分支仅在 CWD=workspace 的读模式下可能出现，workspace 本身也是合法根
        canonical_root.join(raw)
    };
    match abs.canonicalize() {
        Ok(real) => real.starts_with(canonical_root),
        Err(_) => false,
    }
}

/// 注册审计钩子（进程级仅一次；已注册则幂等返回）
static AUDIT_REGISTERED: OnceLock<()> = OnceLock::new();

fn ensure_audit_hook(py: Python<'_>) -> Result<(), AppError> {
    if AUDIT_REGISTERED.get().is_some() {
        return Ok(());
    }
    let hook = Py::new(py, AuditHook).map_err(py_err_to_sandbox)?;
    let sys = py.import("sys").map_err(py_err_to_sandbox)?;
    sys.call_method1("addaudithook", (hook,))
        .map_err(py_err_to_sandbox)?;
    let _ = AUDIT_REGISTERED.set(());
    tracing::info!("沙箱审计钩子已注册（进程级一次性）");
    Ok(())
}

/// CWD + 线程局部 scope 的恢复守卫（错误路径也保证恢复）
struct ScopeGuard {
    original_dir: PathBuf,
}

impl ScopeGuard {
    fn enter(py: Python<'_>, workspace: &Path, runtime_dir: &Path) -> Result<Self, AppError> {
        let read_roots = static_lib_roots(py)?;
        let mut roots = read_roots.clone();
        // venv site-packages（存在才加入；venv 由 installer 惰性创建）
        let venv_site = crate::agent::sandbox::installer::site_packages(
            &crate::agent::sandbox::installer::venv_path(runtime_dir),
        );
        let mut venv_site_str: Option<String> = None;
        if let Some(site) = venv_site
            && let Ok(c) = site.canonicalize()
        {
            roots.push(c);
            venv_site_str = Some(site.to_string_lossy().into_owned());
        }
        let canonical_ws = workspace.canonicalize().map_err(|_| {
            AppError::InvalidPath(format!("workspace 路径无效: {}", workspace.display()))
        })?;
        let original_dir = std::env::current_dir()
            .map_err(|e| AppError::Io(format!("无法获取当前目录: {e}")))?;

        // sys.path 收敛：仅保留 stdlib 目录（site-packages 子树除外）+ venv site-packages——
        // 掐断用户/系统/pyenv site-packages（外部已装包不可见，白名单治理闭环），
        // 同时防脚本经 sys.path 注入读任意外部路径
        let sys = py.import("sys").map_err(py_err_to_sandbox)?;
        let sys_path = sys.getattr("path").map_err(py_err_to_sandbox)?;
        let mut filtered: Vec<String> = venv_site_str.clone().into_iter().collect();
        for entry in sys_path.try_iter().map_err(py_err_to_sandbox)? {
            let entry = entry.map_err(py_err_to_sandbox)?;
            if let Ok(s) = entry.extract::<String>() {
                let under_site = Path::new(&s)
                    .components()
                    .any(|c| c.as_os_str().to_string_lossy().eq_ignore_ascii_case("site-packages"));
                let under_lib_root = PathBuf::from(&s)
                    .canonicalize()
                    .ok()
                    .is_some_and(|c| roots.iter().any(|r| c.starts_with(r)));
                if !under_site && under_lib_root {
                    filtered.push(s);
                }
            }
            // 空串（CWD）、site-packages 与非路径项丢弃：CWD 语义由 chdir(workspace) 承担
        }
        sys.setattr("path", filtered).map_err(py_err_to_sandbox)?;

        std::env::set_current_dir(workspace)
            .map_err(|e| AppError::Io(format!("无法切换工作目录: {e}")))?;
        RUN_SCOPE.with(|cell| {
            *cell.borrow_mut() = Some(RunScope {
                canonical_ws,
                read_roots: roots,
                venv_site: venv_site_str.and_then(|s| PathBuf::from(s).canonicalize().ok()),
            });
        });
        Ok(ScopeGuard { original_dir })
    }
}

impl Drop for ScopeGuard {
    fn drop(&mut self) {
        RUN_SCOPE.with(|cell| {
            *cell.borrow_mut() = None;
        });
        let _ = std::env::set_current_dir(&self.original_dir);
    }
}

/// 执行 Python 脚本（异步入口：GIL 持有是阻塞操作，放 spawn_blocking）。
pub async fn run(workspace: &Path, runtime_dir: &Path, code: &str) -> Result<PyScriptResult, AppError> {
    let ws = workspace.to_path_buf();
    let rt = runtime_dir.to_path_buf();
    let code = code.to_string();
    tokio::task::spawn_blocking(move || run_blocking(&ws, &rt, &code))
        .await
        .map_err(|e| AppError::Sandbox(format!("脚本执行线程异常: {e}")))?
}

/// 脚本执行互斥：CWD 切换是进程全局副作用（chdir 无法按线程隔离），
/// 同一时刻仅允许一个脚本持有 workspace CWD——并发 run_python 排队执行
/// （GIL 本就串行计算，互斥仅牺牲网络等待期的并行度，端侧可接受）。
static EXEC_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn exec_lock() -> &'static Mutex<()> {
    EXEC_LOCK.get_or_init(|| Mutex::new(()))
}

/// 阻塞执行体：GIL 下完成 钩子保障 → scope/CWD 进入 → trace 软中断 → exec → 结果提取
fn run_blocking(workspace: &Path, runtime_dir: &Path, code: &str) -> Result<PyScriptResult, AppError> {
    // 串行化：保证 chdir(workspace) → exec → 恢复 的窗口内没有其他脚本运行
    let _lock = exec_lock()
        .lock()
        .map_err(|_| AppError::Sandbox("脚本执行锁损坏".to_string()))?;
    Python::with_gil(|py| {
        ensure_audit_hook(py)?;
        let deadline = Instant::now() + Duration::from_millis(PY_TIMEOUT_MS);
        let _guard = ScopeGuard::enter(py, workspace, runtime_dir)?;
        exec_script(py, code, deadline)
    })
}

/// 编译并执行脚本：wrapper 源码负责 stdout 捕获与 exec；Rust 侧装配 globals、trace 与结果提取
fn exec_script(py: Python<'_>, code: &str, deadline: Instant) -> Result<PyScriptResult, AppError> {
    let sys = py.import("sys").map_err(py_err_to_sandbox)?;

    // ── trace 软中断：剩余秒数注入命名空间，Python 侧以 monotonic 时钟比对超时 raise ──
    let trace_ns = PyDict::new(py);
    let time = py.import("time").map_err(py_err_to_sandbox)?;
    let remaining_secs: f64 = deadline
        .saturating_duration_since(Instant::now())
        .as_secs_f64();
    trace_ns
        .set_item("_t", time)
        .map_err(py_err_to_sandbox)?;
    trace_ns
        .set_item("_remaining", remaining_secs)
        .map_err(py_err_to_sandbox)?;
    const TRACE_SRC: &str = "\
_deadline = _t.monotonic() + _remaining
def _fac_trace(frame, event, arg):
    if _t.monotonic() > _deadline:
        raise TimeoutError('执行超时')
    return _fac_trace
";
    py.run(&cstr(TRACE_SRC)?, Some(&trace_ns), None)
        .map_err(py_err_to_sandbox)?;
    let trace_fn = trace_ns
        .get_item("_fac_trace")
        .map_err(py_err_to_sandbox)?
        .ok_or_else(|| AppError::Sandbox("trace 函数缺失".to_string()))?;

    // ── 脚本 globals：user code 的顶层命名空间 ──
    let user_globals = PyDict::new(py);
    user_globals
        .set_item("__name__", "__fac_sandbox__")
        .map_err(py_err_to_sandbox)?;

    // ── wrapper globals：_code / _g 由 Rust 注入，wrapper 负责 stdout 捕获 ──
    let wrapper_globals = PyDict::new(py);
    wrapper_globals
        .set_item("_code", code)
        .map_err(py_err_to_sandbox)?;
    wrapper_globals
        .set_item("_g", &user_globals)
        .map_err(py_err_to_sandbox)?;

    const WRAPPER_SRC: &str = "\
import io as _io
import contextlib as _contextlib
_buf = _io.StringIO()
with _contextlib.redirect_stdout(_buf):
    exec(_code, _g)
";

    // settrace → exec → 清 trace（错误路径必须清理，否则过期 deadline 毒化后续解释器调用）
    sys.call_method1("settrace", (&trace_fn,))
        .map_err(py_err_to_sandbox)?;
    let exec_outcome = py.run(&cstr(WRAPPER_SRC)?, Some(&wrapper_globals), None);
    let _ = sys.call_method1("settrace", (py.None(),));

    let () = match exec_outcome {
        Ok(()) => (),
        Err(err) => return Err(script_err_to_sandbox(py, err)),
    };

    // ── 结果提取：stdout + 顶层 result 变量 ──
    let buf = wrapper_globals
        .get_item("_buf")
        .map_err(py_err_to_sandbox)?
        .ok_or_else(|| AppError::Sandbox("stdout 缓冲缺失".to_string()))?;
    let stdout: String = buf
        .call_method0("getvalue")
        .and_then(|v| v.extract())
        .map_err(py_err_to_sandbox)?;
    let result = match user_globals.get_item("result") {
        Ok(Some(v)) => {
            if v.is_none() {
                None
            } else {
                match py_to_json(&v) {
                    Ok(json) => Some(json),
                    Err(_) => Some(serde_json::Value::String(format!("{v}"))),
                }
            }
        }
        _ => None,
    };
    Ok(PyScriptResult {
        stdout: truncate_output(stdout),
        result,
    })
}

/// 脚本异常 → AppError 分类映射：TimeoutError → 超时；PermissionError（审计钩子）→ 原文；
/// 其余 → 类型名 + 摘要（回传模型自纠）
fn script_err_to_sandbox(py: Python<'_>, err: PyErr) -> AppError {
    if err.is_instance_of::<PyTimeoutError>(py) {
        return AppError::Sandbox("执行超时".to_string());
    }
    let msg = err.value(py).to_string();
    if err.is_instance_of::<PyPermissionError>(py) {
        return AppError::Sandbox(msg);
    }
    let type_name = err
        .get_type(py)
        .name()
        .map(|n| n.to_string())
        .unwrap_or_else(|_| "Unknown".to_string());
    AppError::Sandbox(truncate_output(format!("{type_name}: {msg}")))
}

/// PyErr → AppError::Sandbox（解释器基础操作失败）
fn py_err_to_sandbox(e: PyErr) -> AppError {
    AppError::Sandbox(e.to_string())
}

/// 静态源码 → CStr（pyo3 0.24 的 Python::run 接受 &CStr；源码不含 NUL 字节，失败即内部错误）
fn cstr(src: &'static str) -> Result<std::ffi::CString, AppError> {
    std::ffi::CString::new(src)
        .map_err(|_| AppError::Internal("沙箱源码含 NUL 字节".to_string()))
}

/// py 对象 → serde_json Value（bool 先于 int 判定——bool 是 int 子类；
/// 不支持的类型返回 Err，调用方降级为 repr 字符串）
fn py_to_json(v: &Bound<'_, PyAny>) -> Result<serde_json::Value, ()> {
    if v.is_none() {
        return Ok(serde_json::Value::Null);
    }
    if v.is_instance_of::<PyBool>() {
        let b: bool = v.extract().map_err(|_| ())?;
        return Ok(serde_json::Value::Bool(b));
    }
    if v.is_instance_of::<PyInt>() {
        if let Ok(i) = v.extract::<i64>() {
            return Ok(serde_json::Value::Number(i.into()));
        }
        if let Ok(u) = v.extract::<u64>() {
            return Ok(serde_json::Value::Number(u.into()));
        }
        return Err(());
    }
    if v.is_instance_of::<PyFloat>() {
        let f: f64 = v.extract().map_err(|_| ())?;
        return serde_json::Number::from_f64(f)
            .map(serde_json::Value::Number)
            .ok_or(());
    }
    if v.is_instance_of::<PyString>() {
        let s: String = v.extract().map_err(|_| ())?;
        return Ok(serde_json::Value::String(s));
    }
    if let Ok(list) = v.downcast::<PyList>() {
        let mut arr = Vec::with_capacity(list.len());
        for item in list.iter() {
            arr.push(py_to_json(&item)?);
        }
        return Ok(serde_json::Value::Array(arr));
    }
    if let Ok(dict) = v.downcast::<PyDict>() {
        let mut map = serde_json::Map::with_capacity(dict.len());
        for (k, val) in dict.iter() {
            let key = k
                .extract::<String>()
                .or_else(|_| k.str().and_then(|s| s.extract()))
                .map_err(|_| ())?;
            map.insert(key, py_to_json(&val)?);
        }
        return Ok(serde_json::Value::Object(map));
    }
    Err(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 基础执行：stdout 捕获 + result 变量 JSON 化
    #[tokio::test]
    async fn test_run_basic_stdout_and_result() {
        let ws = tempfile::tempdir().expect("tempdir");
        let out = run(ws.path(), ws.path(), "print('hello')\nresult = 1 + 2\n")
            .await
            .expect("run ok");
        assert_eq!(out.stdout.trim(), "hello");
        assert_eq!(out.result, Some(serde_json::json!(3)));
    }

    /// 无 result 变量 → None；result 为复合结构（dict/list）正确转换
    #[tokio::test]
    async fn test_run_result_structures() {
        let ws = tempfile::tempdir().expect("tempdir");
        let out = run(ws.path(), ws.path(), "print('x')").await.expect("run ok");
        assert_eq!(out.result, None);
        let out = run(
            ws.path(),
            ws.path(),
            "result = {'nums': [1, 2.5, True], 'text': '中文', 'none': None}\n",
        )
        .await
        .expect("run ok");
        assert_eq!(
            out.result,
            Some(serde_json::json!({"nums": [1, 2.5, true], "text": "中文", "none": null}))
        );
    }

    /// 进程事件拦截：subprocess 执行被审计钩子硬拒
    #[tokio::test]
    async fn test_run_blocks_subprocess() {
        let ws = tempfile::tempdir().expect("tempdir");
        let err = run(ws.path(), ws.path(), "import subprocess\nsubprocess.run(['ls'])\n")
            .await
            .expect_err("must block");
        assert!(
            matches!(err, AppError::Sandbox(ref m) if m.contains("进程操作")),
            "err: {err:?}"
        );
    }

    /// 进程事件拦截：ctypes 调 libc 绕行面被封
    #[tokio::test]
    async fn test_run_blocks_ctypes_dlopen() {
        let ws = tempfile::tempdir().expect("tempdir");
        let err = run(ws.path(), ws.path(), "import ctypes\nctypes.CDLL('libc.so.6')\n")
            .await
            .expect_err("must block");
        assert!(matches!(err, AppError::Sandbox(ref m) if m.contains("进程操作")));
    }

    /// 文件收口：workspace 内读写放行（相对路径按 workspace 解析）
    #[tokio::test]
    async fn test_run_allows_workspace_file_access() {
        let ws = tempfile::tempdir().expect("tempdir");
        std::fs::write(ws.path().join("in.txt"), "data").expect("write");
        let out = run(
            ws.path(),
            ws.path(),
            "result = open('in.txt').read()\nopen('out.txt', 'w').write('ok')\n",
        )
        .await
        .expect("run ok");
        assert_eq!(out.result, Some(serde_json::json!("data")));
        assert_eq!(
            std::fs::read_to_string(ws.path().join("out.txt")).expect("read"),
            "ok"
        );
    }

    /// 文件收口：workspace 外绝对路径读 / 写均拒绝
    #[tokio::test]
    async fn test_run_blocks_outside_file_access() {
        let ws = tempfile::tempdir().expect("tempdir");
        let err = run(ws.path(), ws.path(), "open('/etc/passwd').read()")
            .await
            .expect_err("must block");
        assert!(matches!(err, AppError::Sandbox(ref m) if m.contains("越出项目路径")));
        let err = run(ws.path(), ws.path(), "open('/tmp/evil.txt', 'w').write('x')")
            .await
            .expect_err("must block");
        assert!(matches!(err, AppError::Sandbox(ref m) if m.contains("越出项目路径")));
    }

    /// 文件收口：`..` 字面穿越拒绝；脚本 os.chdir 被禁（防相对路径基准漂移）
    #[tokio::test]
    async fn test_run_blocks_traversal_and_chdir() {
        let ws = tempfile::tempdir().expect("tempdir");
        let err = run(ws.path(), ws.path(), "open('../escape.txt', 'w').write('x')")
            .await
            .expect_err("must block");
        assert!(matches!(err, AppError::Sandbox(ref m) if m.contains("越出项目路径")));
        let err = run(ws.path(), ws.path(), "import os\nos.chdir('/')")
            .await
            .expect_err("must block");
        assert!(matches!(err, AppError::Sandbox(ref m) if m.contains("进程操作")));
    }

    /// 网络不限制：socket 模块可导入并创建套接字对象（不实际连接）
    #[tokio::test]
    async fn test_run_allows_network_import() {
        let ws = tempfile::tempdir().expect("tempdir");
        let out = run(ws.path(), ws.path(), "import socket\nresult = 'net-ok'\n")
            .await
            .expect("socket import must be allowed");
        assert_eq!(out.result, Some(serde_json::json!("net-ok")));
    }

    /// 超时软中断：纯 Python 死循环在 PY_TIMEOUT_MS 内被打断
    #[tokio::test]
    async fn test_run_timeout_interrupt() {
        let ws = tempfile::tempdir().expect("tempdir");
        let start = Instant::now();
        let err = run(ws.path(), ws.path(), "while True:\n    pass\n")
            .await
            .expect_err("must timeout");
        assert!(matches!(err, AppError::Sandbox(ref m) if m.contains("超时")), "err: {err:?}");
        assert!(
            start.elapsed() < Duration::from_millis(PY_TIMEOUT_MS + 5_000),
            "elapsed: {:?}",
            start.elapsed()
        );
    }

    /// 脚本运行时异常 → Sandbox 错误带类型名
    #[tokio::test]
    async fn test_run_runtime_error_mapped() {
        let ws = tempfile::tempdir().expect("tempdir");
        let err = run(ws.path(), ws.path(), "1 / 0").await.expect_err("must err");
        assert!(matches!(err, AppError::Sandbox(ref m) if m.contains("ZeroDivisionError")));
    }
}

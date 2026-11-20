# 步骤 05：Python 沙箱运行时（pyo3 封装）

> 文件：`src-tauri/src/agent/sandbox/py.rs`
> 依赖：[步骤 02](./02-sandbox-whitelist.md)、[步骤 03](./03-sandbox-installer.md)

---

## 目标

封装 pyo3 嵌入式解释器为统一沙箱执行入口：**审计钩子**（禁进程执行 + 文件访问限定项目路径）、网络不限制、trace 软中断超时、stdout 捕获、返回值 JSON 化。供 run_python 工具调用。

> 安全模型修订说明（2026-11-19 用户决策）：废弃 meta_path import 白名单——stdlib 全量可导入、网络模块全开放；限制下沉到行为层审计钩子（PEP 578）。

---

## 模块结构

```
src-tauri/src/agent/sandbox/py.rs    ← CPython 嵌入封装（单文件）
```

---

## 核心定义

```rust
/// Python 脚本执行结果
pub struct PyResult {
    /// stdout 捕获输出（截断至 OUTPUT_MAX_BYTES）
    pub stdout: String,
    /// 脚本若定义了顶层变量 `result`，则 JSON 序列化返回；未定义时为 None
    /// （无法 JSON 化的对象降级为其 repr 字符串）
    pub result: Option<serde_json::Value>,
}

/// 执行 Python 脚本。
/// 错误形态：语法/运行时异常 → Sandbox(带异常类型与摘要)；
/// 超时 → Sandbox("执行超时")；
/// 进程事件 → Sandbox("脚本禁止执行进程操作: <event>")；
/// 越界文件访问 → Sandbox("脚本文件访问越出项目路径: <path>")。
pub async fn run(workspace: &Path, runtime_dir: &Path, code: &str) -> Result<PyResult, AppError>;
```

### 实现约束（伪代码级）

```
每次执行（GIL 全局解释器，同一时刻仅一个脚本在跑）：

1. 审计钩子（sys.addaudithook，进程级注册一次，策略数据来自步骤 02）：
   钩子回调（Python 侧函数，Rust 注入）按事件分派：
   ├─ event ∈ PROCESS_BLOCK_EVENTS
   │      → raise PermissionError("脚本禁止执行进程操作: <event>")
   ├─ event ∈ FILE_AUDIT_EVENTS（含 open）
   │      → 取事件参数中的路径；相对路径按 workspace 解析；
   │        is_path_allowed(path, workspace) 为假
   │        → raise PermissionError("脚本文件访问越出项目路径: <path>")
   └─ 其余事件（含 open_code、socket.* 等网络事件）→ 放行
   工作路径注入：钩子闭包读取进程级状态槽（run() 每次执行前写入当前
   workspace，执行后清空）——钩子注册一次不可移除，路径随调用变化。
   注意：审计钩子不可被脚本移除（PEP 578 保证）；脚本自加钩子只能叠加不能撤销。

2. 超时软中断：执行线程上 sys.settrace 钩子，每 bytecode 事件比对
   deadline，超时 raise TimeoutError —— trace 覆盖纯 Python 字节码；
   **残余风险**：长时 C 扩展调用期间 trace 不触发，只能在调用返回后检测——
   执行外部再套 tokio::time::timeout，超时后标记失败并放弃该线程结果
   （解释器继续存活供后续调用；此风险已在用户决策中接受并写入 ADR 修订）。

3. stdout 捕获：contextlib.redirect_stdout 绑定 io.StringIO 执行完毕取回。

4. 结果提取：执行后读 globals()["result"] → py↔serde_json 转换
   （dict/list/str/int/float/bool/None 直转；其余类型取 repr 降级）。

执行体放 tokio::task::spawn_blocking（GIL 持有是阻塞操作）；
pyo3::Python::with_gil 包裹全过程。
```

---

## 调用关系

```
run_python 工具（步骤 06）
    ├─▶ whitelist::scan_py_imports → find_package → installer::ensure_package（白名单内缺失包提前装）
    └─▶ sandbox::py::run(workspace, runtime_dir, code)
            ├─▶ 审计钩子：进程事件硬拒 / 文件事件路径收口（策略来自步骤 02）
            ├─▶ settrace deadline（软中断）+ 外层 tokio timeout（兜底等待）
            └─▶ redirect_stdout 捕获 → result 提取 → PyResult
```

---

## 设计要点

1. **审计钩子替代 import 白名单的理由**：用户决策开放网络后，socket/urllib/http 必须可导入；而 os/sys 也不能整体禁（pandas/numpy 等三方库 import 时依赖它们）。行为级拦截（做进程操作才拒、越界才拒）既放行库的正常内部依赖，又精确封死两条红线。
2. **ctypes 面必须封死**：纯 Python 拦 subprocess 不够，`ctypes.CDLL("libc").system()` 可直接绕到 shell——dlopen/dlsym/call_function 事件在 PROCESS_BLOCK_EVENTS 中一并拦截。
3. **钩子注册一次 + 状态槽传路径**：addaudithook 不可撤销，每次执行重复注册会无限堆积；钩子读进程级状态槽获取当前 workspace，GIL 串行保证槽值与执行一一对应。
4. **相对路径按 workspace 解析**：脚本 `open("data.csv")` 的意图是 workspace 内文件——钩子把相对路径 join 到 workspace 再做 realpath 收口，符合 AI 脚本语义且避免 process 级 os.chdir 的全局副作用。
5. **软中断是 pyo3 原案已知代价**：trace 覆盖不到 C 扩展调用窗口、超时无法强杀——用户决策明确接受；外层 tokio timeout 保证调用方不无限等待，错误如实回报模型。
6. **result 变量约定**：Python 无「最后表达式」语义，约定顶层 `result` 变量为返回值，desc 中向模型说明——比解析 stdout 更结构化，stdout 保留给人类可读日志输出。

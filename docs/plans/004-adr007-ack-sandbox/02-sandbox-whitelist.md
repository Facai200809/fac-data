# 步骤 02：沙箱策略模块（安装白名单 + 审计钩子策略 + import 预扫描）

> 文件：`src-tauri/src/agent/sandbox/mod.rs`、`src-tauri/src/agent/sandbox/whitelist.rs`
> 依赖：[步骤 01](./01-shared-foundation.md)

---

## 目标

定义沙箱的两类策略数据：**安装白名单**（治理自动装什么包，不承担运行时行为限制）与**审计钩子策略**（进程事件黑名单 + 文件路径收口判定，供步骤 05 的运行时钩子消费），并提供脚本 import 预扫描。

> 安全模型修订说明（2026-11-19 用户决策）：网络全开放、禁进程执行、文件访问限定项目路径。原「stdlib import 白名单」与「meta_path 拦截」设计**废弃**——限制下沉到行为层（审计钩子），import 层不再做白名单拦截。

---

## 模块结构

```
src-tauri/src/agent/sandbox/
├── mod.rs          ← 门面导出 + 限额常量（文件顶部集中，便于手动调整）
└── whitelist.rs    ← 安装白名单 + 审计策略常量 + 路径收口纯函数 + 预扫描
```

---

## 核心定义

### sandbox/mod.rs 限额常量（集中定义，供 js/py 引用）

```rust
/// JS 执行总超时（毫秒，含 fetch 等待）
pub const JS_TIMEOUT_MS: u64 = 10_000;
/// Python 执行超时（毫秒）；安装三方库另有独立超时（installer）
pub const PY_TIMEOUT_MS: u64 = 30_000;
/// JS 沙箱内存上限（字节）
pub const JS_MEMORY_LIMIT: usize = 256 * 1024 * 1024;
/// 脚本输出（stdout / 返回值）文本上限（字节），超出截断并附标记
pub const OUTPUT_MAX_BYTES: usize = 64 * 1024;
/// fetch 响应体读取上限（字节），超出截断
pub const FETCH_BODY_MAX_BYTES: usize = 10 * 1024 * 1024;
/// read_file 单次读取大小上限（字节）
pub const FILE_READ_MAX_BYTES: u64 = 1024 * 1024;
```

### whitelist.rs 类型定义

```rust
/// 白名单内的三方库条目（版本锁定，行为可审计）
pub struct PyPackage {
    /// pip 包名（安装用）
    pub name: &'static str,
    /// import 名（与 pip 包名可能不同，如 scikit-learn → sklearn）
    pub import_name: &'static str,
    /// 版本锁定约束（uv pip install 的 == 语义）
    pub version: &'static str,
}

/// 三方库安装白名单：首包为空占位（用户决策：按需增补、不预装、不捆绑 wheel）。
/// 增补只治理「允许自动安装的包」——运行时行为不受此表限制。
pub const PY_PACKAGE_WHITELIST: &[PyPackage] = &[];

/// 进程执行类审计事件黑名单（Python 侧禁 bash/进程的落点）。
/// 覆盖 PEP 578 进程类事件 + ctypes 动态装载（堵 ctypes 调 libc system() 的绕行面）：
pub const PROCESS_BLOCK_EVENTS: &[&str] = &[
    "os.system", "os.exec", "os.fork", "os.forkpty", "os.spawn",
    "os.posix_spawn", "os.startfile", "subprocess.Popen",
    "pty.spawn", "ctypes.dlopen", "ctypes.dlsym", "ctypes.call_function",
];

/// 文件访问类审计事件（路径收口覆盖面）：open / os.remove / os.rename / os.mkdir /
/// os.rmdir / os.truncate / os.link / os.symlink / os.listdir / os.scandir / os.chdir /
/// shutil.copyfile 等。`open_code`（import 加载器专用）**不在**收口范围——放行以支撑白名单包导入。
pub const FILE_AUDIT_EVENTS: &[&str] = &[/* PEP 578 文件事件全集，编码时核对 */];

/// 路径收口判定（纯函数，独立单测）：路径（含相对路径，按 workspace 解析）
/// 经 realpath 归一后是否落在 workspace 内。跟随符号链接——软链逃逸同被拒。
pub fn is_path_allowed(path: &str, workspace: &Path) -> bool;
```

### 函数签名

```rust
/// 预扫描脚本源码中的顶层 import / from-import 语句，提取模块名集合。
/// 仅做静态词法提取（不执行脚本），动态 import 由运行时天然报 ImportError 兜底。
/// 用途：命中安装白名单的缺失包提前安装（步骤 03）；非白名单三方模块快速拒绝。
pub fn scan_py_imports(code: &str) -> Vec<String>;

/// 按模块名查安装白名单条目
pub fn find_package(module: &str) -> Option<&'static PyPackage>;

/// 校验安装请求：包名必须命中白名单且版本取白名单锁定值，否则 Err(AppError::Sandbox)
pub fn validate_install(name: &str, version: &str) -> Result<(), AppError>;
```

---

## 调用关系

```
run_python 工具（步骤 06）
    ├─▶ scan_py_imports(code) → find_package 命中 → installer::ensure_package()（步骤 03）
    │                        → 未命中且非 stdlib → 快速拒绝（错误文本给指引）
    └─▶ py::run()（步骤 05：审计钩子消费 PROCESS_BLOCK_EVENTS / FILE_AUDIT_EVENTS / is_path_allowed）
```

---

## 设计要点

1. **白名单只管安装、审计钩子只管运行**：职责分离后，网络开放（socket/urllib/requests 全部可用）与「禁进程/禁越界文件」两个限制互不干扰——import 层不做拦截，行为层硬拒。
2. **venv 即白名单的运行时投影**：venv 只可能经由 installer（强制过 validate_install）写入，所以「白名单外的第三方包」在运行时天然 ImportError，无需 meta_path。
3. **进程拦截含 ctypes 面**：纯 Python 层禁 subprocess 不够——`ctypes.CDLL("libc.so").system(...)` 可绕行，dlopen/dlsym/call_function 事件一并拦截才能闭环。
4. **is_path_allowed 做成纯函数**：路径判定逻辑（realpath 归一、前缀匹配、软链逃逸）独立单测，审计钩子只是它的调用方——安全核心逻辑可脱离解释器测试。
5. **os.chdir 一并禁**：chdir 是进程全局副作用（影响应用其他线程），且会破坏钩子的相对路径解析基准。

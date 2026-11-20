# 步骤 03：沙箱安装器（uv venv 管理 + 白名单内自动安装）

> 文件：`src-tauri/src/agent/sandbox/installer.rs`
> 依赖：[步骤 02](./02-sandbox-whitelist.md)

---

## 目标

管理应用级 Python venv（uv 创建），提供白名单内三方库的联网安装能力。安装是**应用侧行为**（主进程 spawn uv 子进程），不是脚本能力——脚本运行时仍无进程/网络接口。

---

## 模块结构

```
src-tauri/src/agent/sandbox/installer.rs    ← venv 确保 + 白名单安装（单文件）
```

---

## 核心定义

```rust
/// 安装超时（毫秒）：网络下载 + 解压的宽松上限，与脚本执行超时分离
pub const INSTALL_TIMEOUT_MS: u64 = 120_000;

/// 确保 venv 存在：`uv venv <runtime_dir>/venv --python <锁定版本>`
/// 目录不存在时创建；已存在时幂等跳过。首次调用失败给出可读错误（uv 未安装等）。
pub async fn ensure_venv(runtime_dir: &Path) -> Result<PathBuf, AppError>;

/// 确保包已安装：venv site-packages 中按包名探测是否已装（避免重复联网）；
/// 缺失时执行 `uv pip install --python <venv> <name>==<version>`（版本必须先过
/// whitelist::validate_install 校验）。返回是否实际执行了安装（供日志与重试逻辑）。
pub async fn ensure_package(
    runtime_dir: &Path,
    pkg: &PyPackage,
) -> Result<bool, AppError>;
```

### 实现约束（伪代码级）

- 子进程调用统一走 `tokio::process::Command` + `tokio::time::timeout(INSTALL_TIMEOUT_MS)`，超时 kill 并返回 `AppError::Sandbox("安装超时")`。
- uv 的 stderr 摘要（截断后）进错误文本与 tracing 日志，便于诊断；**不得**包含脚本内容等用户数据。
- 探测已装包：解析 `<venv>/lib/python*/site-packages/`（或 Windows `Lib/site-packages`）目录下 `dist-info` 目录名前缀匹配包名（归一化 `-`/`_`），不调用 python -m pip list（避免再起解释器）。
- 并发去重：模块级 `Mutex<HashSet<String>>` 记录安装中/已完成的包名，避免同轮多个工具调用并发重复安装。

---

## 调用关系

```
run_python（步骤 06）
    └─▶ scan_py_imports → find_package 命中且未安装
            └─▶ installer::ensure_venv(runtime_dir)      // 幂等
            └─▶ installer::ensure_package(pkg)           // uv pip install（白名单校验在前）
                    └─▶ py::run()（安装完成后执行脚本，步骤 05）
```

---

## 设计要点

1. **安装器是应用侧能力、与沙箱隔离**：限制约束的是**脚本**——脚本拿不到进程接口（步骤 05 审计钩子拦截），网络虽开放但安装治理只认白名单；安装动作由主进程执行 uv 子进程完成，包名与版本在调用前强制过 `validate_install`。
2. **uv 而非 python -m pip**：uv 无需目标解释器内执行、速度快、依赖解析可靠，且符合项目工具链偏好；版本锁定的约束语义（`==`）在调用前由白名单强制。
3. **venv 惰性创建**：不用 run_js / run_python 的会话永远不创建 venv、不触网；首次 run_python 才 ensure。
4. **uv 可用性是运行前置**：开发期系统 uv；分发期需随应用打包 uv 静态二进制并指路——属打包分发问题，本计划范围边界（见 README），installer 内将「uv 不存在」包装为带指引的 `Sandbox` 错误。

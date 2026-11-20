# 步骤 01：shared 基础扩展（Cargo 依赖 + Sandbox 错误 + runtime_dir 接线）

> 文件：`src-tauri/Cargo.toml`、`src-tauri/src/shared/error.rs`、`src-tauri/src/shared/tool.rs`、`src-tauri/src/agent/react_loop.rs`、`src-tauri/src/app/agent.rs`
> 依赖：无

---

## 目标

补齐沙箱所需的全部基础设施：外部依赖、`AppError::Sandbox` 错误变体、`ToolContext.runtime_dir` 字段及 app → loop → context 的透传链路。

---

## 模块结构

```
src-tauri/
├── Cargo.toml                  ← 新增 rquickjs / pyo3 依赖
└── src/
    ├── shared/error.rs         ← 新增 Sandbox 变体
    ├── shared/tool.rs          ← ToolContext 新增 runtime_dir
    ├── agent/react_loop.rs     ← LoopRequest 新增 runtime_dir 并透传
    └── app/agent.rs            ← agent_send 解析 app_data_dir 并传入
```

---

## 核心定义

### Cargo.toml 新增依赖

```toml
[dependencies]
# JS 沙箱（QuickJS 嵌入，bundled 编译不依赖系统 quickjs；futures 供 fetch 异步桥接）
rquickjs = { version = "0.9", features = ["bundled", "futures"] }
# Python 嵌入（auto-initialize：首次使用自动 Py_Initialize，无需手动初始化钩子）
pyo3 = { version = "0.24", features = ["auto-initialize"] }
# fetch 宿主函数的 HTTP 客户端（rustls 避免openssl系统依赖）
reqwest = { version = "0.12", default-features = false, features = ["rustls-tls", "json"] }
```

### shared/error.rs 新增变体

```rust
/// 沙箱执行失败（超时、内存超限、白名单拦截、运行时崩溃等）
#[error("沙箱错误: {0}")]
Sandbox(String),
```

`code()` 增加 `"sandbox"` 分支。

### shared/tool.rs ToolContext 扩展

```rust
pub struct ToolContext {
    /// 项目 workspace 文件夹绝对路径（project.path）
    pub workspace: PathBuf,
    /// 沙箱运行时根目录（应用级，跨项目共享；py venv 挂在其下）
    pub runtime_dir: PathBuf,
}
```

### agent/react_loop.rs LoopRequest 扩展

```rust
pub struct LoopRequest {
    // ...既有字段不动...
    /// 沙箱运行时根目录（app 层从 app_data_dir 解析后传入）
    pub runtime_dir: PathBuf,
}
```

`run_loop` 构造 `ToolContext` 处同步补字段。

### app/agent.rs agent_send 组装处

```rust
// 伪代码：AppHandle 解析应用数据目录，py-runtime 为沙箱专用子目录
let runtime_dir = app.path().app_data_dir()?.join("py-runtime");
let req = LoopRequest {
    // ...既有字段...
    runtime_dir,
};
```

---

## 调用关系

```
app/agent.rs（app_data_dir → runtime_dir）
    └─▶ LoopRequest.runtime_dir
            └─▶ react_loop::run_loop
                    └─▶ ToolContext.runtime_dir
                            └─▶ 所有 Tool::execute（ack 组后续使用）
```

---

## 设计要点

1. **runtime_dir 放应用级而非 workspace 级**：py venv 安装的三方库与项目数据无关，跨项目共享一份可避免重复安装浪费磁盘与网络；workspace 内不放解释器运行时，保持 workspace「用户数据 + AI 产物」语义纯净。
2. **runtime_dir 经 ToolContext 注入而非全局变量**：与 workspace 同构，工具保持「上下文入参、无环境依赖」的可测性（测试可传 tempdir）。
3. **Sandbox 独立变体而非复用 Internal**：错误码是前端分支提示的依据（超时/白名单拦截未来可能有专门 UI），混入 internal 丢失语义。
4. **pyo3 用 auto-initialize**：嵌入解释器全局唯一且惰性初始化，免去在 main/lib.rs 挂初始化钩子；GIL 语义见步骤 05。

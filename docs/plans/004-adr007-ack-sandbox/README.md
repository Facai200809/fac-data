# 计划 004：ack 基础 AI 工具包沙箱执行（ADR-007 修订版）

> 决策依据：`decisions/007-unified-tool-system.md`（本计划含一次 ADR 修订，见步骤 08）
> 设计依据：`docs/plans/002-adr007-unified-tool-system/` 已交付的 ack 工具骨架（desc 完整、execute 未启用、未注册）

## 目标

为 ack 组 4 工具（read_file / write_file / run_js / run_python）落地真实 execute：文件读写限定 workspace 收口，JS/Python 走进程内嵌入式沙箱（rquickjs / pyo3），白名单内三方库允许联网自动安装；启用后 ack 组注册进全部三个场景。验证命令：

```bash
cargo check --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml --lib
cargo test --manifest-path src-tauri/Cargo.toml   # 含集成测试（tests/）
python .agents/skills/facai-selfcheck/scripts/selfcheck.py
```

## 用户决策记录（计划前确认）

1. **Python 运行时用 pyo3 原案**（嵌入系统 Python），接受两个工程代价：分发期需打包 Python 运行时；超时只能 trace 软中断（无法强杀）。RustPython 备选被否。
2. **包安装方案（推翻 ADR-007 原「禁包管理器安装」红线）**：不做预装、不捆绑 wheel；**白名单内**三方库允许联网安装；run_python 执行前**预扫描 import**，白名单内缺失包自动安装后重试（优于失败后再安装）。安装白名单用于治理「自动装什么包」，不再承担运行时行为限制职责。
3. **ack 组三场景全注册**（Ask / Dashboard / Report）。
4. **安全模型二次修订（2026-11-19）**：**网络全开放**，不在网络层面做任何限制（含 JS——用户确认给 run_js 注入 fetch 宿主函数）；仅限制两项——**禁执行 bash/进程指令**、**禁访问（读写均禁）非项目路径下的一切文件**（含脚本内文件操作）。运行时限制机制从 import 白名单拦截改为 CPython 审计钩子（audit hook，PEP 578）。

## 安全模型总览（修订后）

| 限制项 | 执行机制 |
|--------|---------|
| 禁 bash / 进程执行 | CPython 审计钩子拦截进程事件（`os.system`/`subprocess.Popen`/`os.exec*`/`os.fork`/`ctypes.dlopen` 等）直接 raise；JS 无任何进程 API（QuickJS 本体不含） |
| 文件访问限定项目路径 | 审计钩子拦截 `open`/`os.*` 文件事件，realpath 归一后判定是否在 workspace 内，越界 raise；相对路径按 workspace 解析；`open_code`（import 加载器专用）放行以支撑白名单包导入；JS 无文件 API，天然无此面 |
| 网络 | **不限制**。Python 全量 stdlib 可导入（socket/urllib/http 等）；JS 注入 fetch 宿主函数（reqwest 桥接） |
| 包安装仅限白名单 | 安装动作由**应用侧** installer 执行（uv），包名与版本必须在内置白名单内才允许安装；venv 内只存在白名单包，白名单外第三方包天然 ImportError |
| 工具层文件收口（不变） | read_file 复用 `data::resolve` 防穿越；write_file 限定 outputs 目录（复用 save_artifact 校验） |

## 架构总览

```
src-tauri/src/
├── shared/
│   ├── error.rs            ← 扩展：新增 Sandbox 变体
│   └── tool.rs             ← 扩展：ToolContext 新增 runtime_dir（沙箱运行时根目录）
├── app/
│   └── agent.rs            ← 扩展：agent_send 组装 LoopRequest 时补 runtime_dir
├── agent/
│   ├── react_loop.rs       ← 扩展：LoopRequest 新增 runtime_dir 并透传 ToolContext
│   ├── sandbox/            ← [新] 沙箱运行时（agent 模块内，ADR-007「builtin 包放 agent」）
│   │   ├── mod.rs          ← [新] 门面 + 限额常量（超时/内存/输出上限，文件顶部集中可调）
│   │   ├── whitelist.rs    ← [新] 安装白名单（包治理）+ 审计钩子策略常量 + 路径收口纯函数 + import 预扫描
│   │   ├── installer.rs    ← [新] uv venv 管理 + 白名单内 pip 安装（应用侧，非脚本能力）
│   │   ├── js.rs           ← [新] rquickjs 封装：interrupt 超时、内存上限、fetch 宿主注入（reqwest 桥接）
│   │   └── py.rs           ← [new] pyo3 封装：GIL、审计钩子（进程拦截 + 文件收口）、trace 超时软中断、py↔JSON
│   └── tools/
│       ├── mod.rs          ← 扩展：ack 组进入场景装配（三场景全注册）
│       ├── ack_tools.rs    ← 扩展：4 工具落地真实 execute，desc 去除「未启用」说明
│       └── output_tools.rs ← 扩展：validate_filename 提取为 pub(crate) 供 write_file 复用
└── tests/
    └── agent_sandbox.rs    ← [新] 沙箱集成测试（JS/Python 执行、白名单拦截、超时、文件收口）

外部依赖（uv CLI）：开发期用系统 uv；分发期随应用打包 uv 静态二进制（另立分发计划，本计划不处理）
```

## 步骤索引

| 步骤 | 文件 | 内容摘要 | 依赖 |
|------|------|----------|------|
| 01 | [01-shared-foundation.md](./01-shared-foundation.md) | Cargo 依赖 + AppError::Sandbox + ToolContext/LoopRequest.runtime_dir 接线 | 无 |
| 02 | [02-sandbox-whitelist.md](./02-sandbox-whitelist.md) | 安装白名单 + 审计钩子策略 + 路径收口纯函数 + import 预扫描 | 01 |
| 03 | [03-sandbox-installer.md](./03-sandbox-installer.md) | uv venv 管理 + 白名单内自动安装 | 02 |
| 04 | [04-sandbox-js.md](./04-sandbox-js.md) | rquickjs 运行时封装（含 fetch 桥接） | 01（与 02/03/05 可并行） |
| 05 | [05-sandbox-py.md](./05-sandbox-py.md) | pyo3 运行时封装（审计钩子 + 软中断超时） | 02, 03 |
| 06 | [06-ack-tools-execute.md](./06-ack-tools-execute.md) | ack 4 工具真实 execute + desc 更新 | 03, 04, 05 |
| 07 | [07-scene-registration.md](./07-scene-registration.md) | ack 组三场景全注册 | 06 |
| 08 | [08-contract-acceptance.md](./08-contract-acceptance.md) | ADR-007 修订 + spec 同步 + 全量验收 | 07 |

## 依赖关系图

```
01 shared 基础 ──┬─▶ 02 白名单 ──▶ 03 安装器 ──▶ 05 pyo3 运行时 ──┐
                 │                                                ├─▶ 06 ack 工具落地 ──▶ 07 场景注册 ──▶ 08 契约+验收
                 └─▶ 04 rquickjs 运行时（与 02/03 并行）──────────┘
```

## 约定（继承 coding-rule.md）

- **依赖方向**：sandbox 放 agent 模块内（ADR-007「builtin 基础包放 agent」），仅依赖 shared + 外部 crate（rquickjs/pyo3/reqwest）；不依赖 data/analysis——read_file 的路径校验**复用** `data::resolve`（agent→data 合法），白名单/安装器不碰 data。
- **错误处理**：统一 `AppError`（本计划新增 `Sandbox` 变体），`?` 传播，禁 unwrap/panic。
- **日志**：tracing；安装、超时、白名单拦截均 warn/info 记录可追溯。
- **注释**：公开 API 中文文档注释。
- **测试归口**：单测内联 `#[cfg(test)]`；跨模块链路（白名单拦截、安装器、端到端工具执行）放 `src-tauri/tests/agent_sandbox.rs`。

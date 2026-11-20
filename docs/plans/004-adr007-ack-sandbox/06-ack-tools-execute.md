# 步骤 06：ack 工具真实 execute 落地

> 文件：`src-tauri/src/agent/tools/ack_tools.rs`、`src-tauri/src/agent/tools/output_tools.rs`
> 依赖：[步骤 03](./03-sandbox-installer.md)、[步骤 04](./04-sandbox-js.md)、[步骤 05](./05-sandbox-py.md)

---

## 目标

将 ack 组 4 工具从「骨架 + 未启用错误」替换为真实实现，desc 同步去除「当前版本未启用」说明并补充行为语义（result 约定、白名单行为、路径限制）。

---

## 模块结构

```
src-tauri/src/agent/tools/
├── output_tools.rs    ← validate_filename 提取为 pub(crate)（复用收口）
└── ack_tools.rs       ← 4 工具 execute 真实实现 + desc 更新
```

---

## 核心定义

### output_tools.rs：校验函数提取（复用优先，同模块内改造）

```rust
/// 校验 filename：非空、不含路径分隔符、不为 "." 或 ".."
/// 由私有 fn 提取为 pub(crate)，write_file 直接复用——不复制第二份（coding-rule §7）
pub(crate) fn validate_filename(filename: &str) -> Result<(), AppError>;
```

### ack_tools.rs 四工具 execute（伪代码）

```rust
// read_file：workspace 全域只读，路径收口复用 data::resolve（防穿越/防绝对路径/防空洞），
// 大小上限 FILE_READ_MAX_BYTES，UTF-8 解码失败 → AppError::DataFormat
ReadFileTool::execute:
    args { path } → data::resolve(&ctx.workspace, &path)?
        → 元数据 size > 上限 → Sandbox 错误
        → std::fs::read_to_string → ToolOutput::text_only(内容)

// write_file：仅限 .facadata/outputs 目录，filename 校验复用 validate_filename，
// 语义与 save_artifact 同落点但无产物类型分类（ack 组是通用能力，save_artifact
// 保留产物契约——两者并存理由写入设计要点）
WriteFileTool::execute:
    args { filename, content } → validate_filename?
        → workspace::ensure_outputs_dir?
        → std::fs::write(outputs_dir/filename)
        → ToolOutput { text: "已写入 <rel_path>（N 字节）", artifacts: [kind=data] }

// run_js：透传 JS 沙箱（fetch 已注入，网络开放）
RunJsTool::execute:
    args { code } → sandbox::js::run(&code).await?
        → ToolOutput::text_only(format!("console 输出:\n{}\n返回值: {}", console, result))

// run_python：预扫描 → 安装 → 执行 三段式
RunPythonTool::execute:
    args { code } → scan_py_imports(&code)
        → stdlib 模块跳过（全量可导入）
        → 白名单三方模块逐个 installer::ensure_package（缺失提前装）
        → 非白名单三方模块 → Sandbox 快速拒绝（错误文本列指引：不在自动安装白名单）
        → sandbox::py::run(&ctx.workspace, &ctx.runtime_dir, &code).await
        → ToolOutput::text_only(stdout + result JSON)
```

### desc 更新要点

- `read_file`：说明「workspace 全域只读，含数据源文件与 .facadata/outputs」。
- `write_file`：说明「仅限 .facadata/outputs 目录」。
- `run_js`：说明「可用 fetch(url, options) 发起 HTTP 请求（返回 {status, ok, headers, body}）；无模块系统、无文件与进程 API；console.log 输出与最后表达式返回值可见」。
- `run_python`：说明「完整 Python 环境：stdlib 全量可用、网络开放；文件读写限定项目路径内、禁止执行进程/shell 命令（审计钩子拦截）；第三方包仅限内置白名单（缺失自动安装）；顶层 result 变量作为返回值返回」。

---

## 调用关系

```
RunPythonTool::execute
    ├─▶ whitelist::scan_py_imports / find_package / validate（步骤 02）
    ├─▶ installer::ensure_venv / ensure_package（步骤 03）
    └─▶ sandbox::py::run（步骤 05）
RunJsTool::execute ──▶ sandbox::js::run（步骤 04）
ReadFileTool::execute ──▶ data::resolve（data 公开 API，agent→data 合法）
WriteFileTool::execute ──▶ output_tools::validate_filename + workspace::outputs_dir
```

---

## 设计要点

1. **read_file 复用 data::resolve 而非重写路径校验**：防穿越/绝对路径/符号链接语义与数据源接入完全一致，单点收口（复用优先决策树：agent→data 依赖合法，无需下沉 shared）。
2. **write_file 与 save_artifact 并存**：save_artifact 是「产物契约」（kind 分类 + 前端渲染面板），write_file 是 ack 通用文件写入（脚本输出落盘、中间结果持久化），落点同目录但语义分层；若合并会让 ack 组依赖产物类型枚举，越界产物语义。
3. **run_python 预扫描快速失败**：非白名单模块在进入解释器前即拒绝，错误文本直白（列出可用模块指引），减少模型无效轮次；安装仅在预扫描确认白名单后触发。
4. **desc 即文档**：模型对工具的理解完全来自 desc，result 约定与白名单行为必须写进 desc，否则模型会假设任意 import 可用或期待 stdout 解析。

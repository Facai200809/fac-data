# 步骤 04：JS 沙箱运行时（rquickjs 封装 + fetch 桥接）

> 文件：`src-tauri/src/agent/sandbox/js.rs`
> 依赖：[步骤 01](./01-shared-foundation.md)（与 02/03/05 可并行）

---

## 目标

封装 rquickjs 为统一沙箱执行入口：超时可中断、内存有上限、无模块系统、无文件/进程 API；**注入 fetch 宿主函数**（用户决策：JS 侧开放网络）。供 run_js 工具调用。

---

## 模块结构

```
src-tauri/src/agent/sandbox/js.rs    ← QuickJS 运行时封装（单文件）
```

---

## 核心定义

```rust
/// JS 脚本执行结果：console 输出 + 最后表达式的 JSON 序列化
pub struct JsResult {
    /// console.log 捕获的输出（截断至 OUTPUT_MAX_BYTES）
    pub console: String,
    /// 脚本最后表达式的值；undefined/null 时为 None；其余 JSON 序列化
    pub result: Option<serde_json::Value>,
}

/// 执行 JS 脚本。错误形态：语法/运行时错误 → Sandbox(带摘要)；超时 → Sandbox("执行超时")。
pub async fn run(code: &str) -> Result<JsResult, AppError>;
```

### fetch 宿主函数契约

```text
fetch(url, options?) → Promise<{
    status: number,        // HTTP 状态码
    ok: boolean,           // status < 400
    headers: object,       // 响应头键值对
    body: string           // 响应体文本（UTF-8，超出 FETCH_BODY_MAX_BYTES 截断）
}>
options: { method?: string(默认 GET), headers?: object, body?: string }
不做流式 / FormData / ArrayBuffer 等完整浏览器 API——AI 脚本场景纯文本响应体足够；
扩展留待实际使用反馈。
```

### 实现约束（伪代码级）

```
AsyncRuntime::new()（rquickjs futures 特性）
    ├─ set_memory_limit(JS_MEMORY_LIMIT)
    ├─ set_max_stack_size(默认档)
    └─ interrupt handler：AtomicBool 到点置位（对同步执行段硬中断）
Context 异步上下文内：
    ├─ 不注册任何模块 loader（无 import/export/require）
    ├─ 注入 console.log / console.error：追加缓冲（复用输出截断）
    ├─ 注入 fetch：Rust async 闭包（reqwest）桥接为 JS Promise，
    │   响应体按 FETCH_BODY_MAX_BYTES 截断；网络不设任何黑白名单
    ├─ 不注入 setTimeout / 文件 / 进程相关宿主函数
    └─ ctx.eval(code) 取完成值（async eval 驱动 Promise job 队列至排空）
外层 tokio::time::timeout(JS_TIMEOUT_MS) 包裹整个驱动过程——
fetch 等待同样受总超时约束；到点返回 Sandbox 超时错误（异步任务被 tokio drop）。
```

---

## 调用关系

```
run_js 工具（步骤 06）
    └─▶ sandbox::js::run(code)
            ├─▶ fetch 宿主 ──▶ reqwest ──▶ 网络（不限制）
            ├─▶ interrupt handler（同步段硬中断）
            ├─▶ tokio timeout（含 fetch 等待的总超时）
            └─▶ console 宿主函数 → 缓冲 → 截断 → JsResult.console
```

---

## 设计要点

1. **JS 侧限制是结构性缺失而非运行时拦截**：QuickJS 本体不含文件/进程 API，宿主不注入即不存在——「禁 bash、禁越界文件」在 JS 侧零代码成立；网络则是主动注入 fetch 后开放。
2. **fetch 用 AsyncRuntime + reqwest 异步桥接**：QuickJS 同步 eval 无法等待 IO；rquickjs 的 futures 特性提供异步驱动循环，fetch 宿主以 Promise 回填——这是注入网络能力的最小可行形态（用户已确认接受此工作量）。
3. **总超时覆盖 fetch 等待**：脚本整体受 JS_TIMEOUT_MS 约束，防止「脚本看似简单但挂在慢请求上」拖死工具调用；tokio timeout 到点直接放弃任务，无需 QuickJS 侧强杀。
4. **无跨调用状态**：每次执行全新 Runtime/Context，脚本间不共享内存与连接——语义隔离，内存泄漏不累积。

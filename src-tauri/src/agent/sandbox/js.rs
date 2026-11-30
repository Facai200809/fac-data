// agent/sandbox/js.rs：QuickJS 嵌入式沙箱（rquickjs 封装，ADR-007 修订版安全模型）。
// 职责：interrupt 超时（覆盖同步死循环与 fetch 等待）、内存上限、无模块系统、
//       无文件/进程 API（结构性缺失——宿主不注入即不存在）；注入 fetch 宿主函数
//       （reqwest 异步桥接，网络**不限制**——2026-11-19 用户决策）。
// 结果约定：脚本设置顶层 `result` 变量作为返回值（与 Python 侧同一约定，JSON.stringify 序列化），
//       console.log / console.error 输出经 __console 数组回传。

use std::sync::OnceLock;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rquickjs::prelude::{Async, List};
use rquickjs::{async_with, AsyncContext, AsyncRuntime, Ctx, Exception, Function};

use crate::agent::sandbox::{FETCH_BODY_MAX_BYTES, JS_MEMORY_LIMIT, JS_TIMEOUT_MS, truncate_output};
use crate::shared::error::AppError;

/// JS 脚本执行结果
#[derive(Debug)]
pub struct JsResult {
    /// console.log / console.error 捕获的输出（截断至 OUTPUT_MAX_BYTES）
    pub console: String,
    /// 脚本若定义了顶层 `result` 变量，则 JSON 序列化返回；未定义时为 None
    pub result: Option<serde_json::Value>,
}

/// 进程纪元毫秒（interrupt 闭包与 deadline 共用的时钟基准）
fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 共享 reqwest 客户端（连接池复用；rustls，无系统 openssl 依赖）
fn http_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(reqwest::Client::new)
}

/// 执行 JS 脚本（含 fetch 等待，总超时 JS_TIMEOUT_MS）。
/// 错误形态：语法/运行时错误 → Sandbox(带摘要)；超时（含死循环）→ Sandbox("执行超时")。
pub async fn run(code: &str) -> Result<JsResult, AppError> {
    let code = code.to_string();
    let started = now_ms();
    tokio::time::timeout(Duration::from_millis(JS_TIMEOUT_MS), async move {
        run_inner(&code, started).await
    })
    .await
    .map_err(|_| AppError::Sandbox("执行超时".to_string()))?
}

/// 内部执行体：运行时构建 → PRELUDE 注入 → 用户代码 → job 队列排空 → 结果提取
async fn run_inner(code: &str, started: i64) -> Result<JsResult, AppError> {
    let rt = AsyncRuntime::new().map_err(js_err)?;
    // set_memory_limit 是异步方法（内存上限立即生效于后续执行）
    rt.set_memory_limit(JS_MEMORY_LIMIT).await;
    // interrupt：字节码执行点轮询——同步死循环与异步等待统一由 deadline 硬中断
    // （tokio timeout 无法打断进行中的 eval poll，此 handler 才是真正的超时机制）
    let deadline = AtomicI64::new(started + JS_TIMEOUT_MS as i64);
    rt.set_interrupt_handler(Some(Box::new(move || {
        now_ms() > deadline.load(Ordering::Relaxed)
    })))
    .await;
    let ctx = AsyncContext::full(&rt).await.map_err(js_err)?;

    async_with!(ctx => |ctx| {
        eval_prelude(&ctx)?;
        // 用户代码包进 async 函数：顶层 await 可用，异常统一落 __facErr。
        // QuickJS 的 async 函数体以 job 形式调度——结果读取必须在 rt.idle() 排空之后。
        let wrapped = format!("{WRAP_HEAD}{code}{WRAP_TAIL}");
        if let Err(e) = ctx.eval::<(), _>(wrapped.into_bytes()) {
            return Err(eval_err_to_sandbox(&ctx, e));
        }
        Ok::<(), AppError>(())
    })
    .await?;

    // 排空 Promise job 队列：__facMain 体、fetch 调用与用户 async IIFE 在此期间完成
    rt.idle().await;

    async_with!(ctx => |ctx| {
        // EPILOGUE 在 job 排空后执行：此时 result / __console / __facErr 均已就绪
        if let Err(e) = ctx.eval::<(), _>(EPILOGUE.as_bytes().to_vec()) {
            return Err(eval_err_to_sandbox(&ctx, e));
        }
        let err: Option<String> = ctx.globals().get("__facErrText").map_err(js_err)?;
        if let Some(msg) = err
            && !msg.is_empty()
        {
            return Err(AppError::Sandbox(truncate_output(msg)));
        }
        let console: String = ctx
            .globals()
            .get("__consoleText")
            .map_err(js_err)?;
        let result_json: Option<String> = ctx
            .globals()
            .get("__resultJson")
            .map_err(js_err)?;
        let result = match result_json {
            Some(s) => serde_json::from_str(&s).ok(),
            None => None,
        };
        Ok::<JsResult, AppError>(JsResult {
            console: truncate_output(console),
            result,
        })
    })
    .await
    .map(Ok)?
}

/// PRELUDE：console 注入（写 __console 数组）+ fetch 注入（Rust 原生 async 函数 + JS 适配层）。
/// 全部以 JS 全局变量形态存在，不依赖 Rust 闭包捕获状态——规避 ctx 跨 await 限制。
const PRELUDE_SRC: &str = r#"
var __console = [];
function __consolePush(args, prefix) {
    prefix = prefix || '';
    var parts = [];
    for (var i = 0; i < args.length; i++) parts.push(String(args[i]));
    __console.push(prefix + parts.join(' '));
    return undefined;
}
var console = {
    log: function() { return __consolePush(arguments); },
    error: function() { return __consolePush(arguments, '[error] '); }
};
var __nativeFetch = __nativeFetchValue;
var fetch = async function(url, opts) {
    opts = opts || {};
    var method = String(opts.method || 'GET').toUpperCase();
    var headers = JSON.stringify(opts.headers || {});
    var body = (opts.body === undefined || opts.body === null) ? null : String(opts.body);
    var res = await __nativeFetch(String(url), method, headers, body);
    if (res[4] !== '') throw new Error(res[4]);
    return { status: res[0], ok: res[1], headers: JSON.parse(res[2]), body: res[3] };
};
"#;

/// 用户代码包装：QuickJS（rquickjs eval）运行在**严格模式**——未声明变量赋值抛
/// ReferenceError，故预声明 `var result` 承接结果约定；顶层 await 包进 async 函数执行
/// （QuickJS 的 async 函数体以 job 调度，结果读取在 rt.idle() 之后）。
/// 注意：用户代码内 `var result` 会遮蔽预声明变量——desc 已要求直接赋值。
const WRAP_HEAD: &str = "var __facErr = null;\nvar result;\nasync function __facMain() {\n";
const WRAP_TAIL: &str = "\n}\nvar __facP = __facMain();\nif (__facP && __facP.then) {\n    __facP.catch(function (e) {\n        __facErr = (e && e.message) ? e.message : String(e);\n    });\n}\n";

/// EPILOGUE：结果约定读取——result 变量 JSON 化 + console 文本拼接 + 错误捕获
const EPILOGUE: &str = r#"
var __facHadError = (__facErr !== null);
var __facErrText = __facErr === null ? '' : __facErr;
var __resultJson = (typeof result === 'undefined' || result === null) ? null : JSON.stringify(result);
var __consoleText = __console.join('\n');
"#;

/// 注入 PRELUDE：native_fetch 宿主函数先挂全局，PRELUDE 引用之
fn eval_prelude(ctx: &Ctx<'_>) -> Result<(), AppError> {
    let native_fetch = Function::new(ctx.clone(), Async(fetch_native)).map_err(js_err)?;
    ctx.globals()
        .set("__nativeFetchValue", native_fetch)
        .map_err(js_err)?;
    ctx.eval::<(), _>(PRELUDE_SRC.as_bytes().to_vec())
        .map_err(|e| AppError::Sandbox(truncate_output(e.to_string())))?;
    Ok(())
}

/// fetch 原生实现：返回 List([status, ok, headers_json, body, error])（rquickjs tuple 需 List 包装）。
/// 网络不做任何黑白名单（用户决策）；响应体超 FETCH_BODY_MAX_BYTES 截断。
async fn fetch_native(
    url: String,
    method: String,
    headers_json: String,
    body: Option<String>,
) -> List<(i32, bool, String, String, String)> {
    let (status, ok, headers_json, body, err) = fetch_inner(url, method, headers_json, body).await;
    List((status, ok, headers_json, body, err))
}

/// fetch 实际请求逻辑（返回值经 fetch_native 包装为 List）
async fn fetch_inner(
    url: String,
    method: String,
    headers_json: String,
    body: Option<String>,
) -> (i32, bool, String, String, String) {
    let mut req = match reqwest::Method::from_bytes(method.as_bytes()) {
        Ok(m) => http_client().request(m, &url),
        Err(_) => {
            return (0, false, "{}".into(), String::new(), format!("非法 HTTP 方法: {method}"));
        }
    };
    if let Ok(map) =
        serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&headers_json)
    {
        for (k, v) in map {
            if let Some(s) = v.as_str() {
                req = req.header(k, s);
            }
        }
    }
    if let Some(b) = body {
        req = req.body(b);
    }
    let resp = match req.send().await {
        Ok(r) => r,
        Err(e) => return (0, false, "{}".into(), String::new(), format!("请求失败: {e}")),
    };
    let status = resp.status().as_u16() as i32;
    let ok = !resp.status().is_client_error() && !resp.status().is_server_error();
    let mut headers = serde_json::Map::new();
    for (k, v) in resp.headers().iter() {
        if let Ok(val) = v.to_str() {
            headers.insert(
                k.as_str().to_string(),
                serde_json::Value::String(val.to_string()),
            );
        }
    }
    let headers_json = serde_json::to_string(&headers).unwrap_or_else(|_| "{}".into());
    // 响应体流式累积，超限截断（避免大响应撑爆内存）
    let mut body_bytes: Vec<u8> = Vec::new();
    let mut truncated = false;
    let mut stream = resp.bytes_stream();
    use futures::StreamExt;
    while let Some(chunk) = stream.next().await {
        match chunk {
            Ok(bytes) => {
                let remain = FETCH_BODY_MAX_BYTES.saturating_sub(body_bytes.len());
                if bytes.len() > remain {
                    body_bytes.extend_from_slice(&bytes[..remain]);
                    truncated = true;
                    break;
                }
                body_bytes.extend_from_slice(&bytes);
            }
            Err(e) => {
                return (
                    status,
                    ok,
                    headers_json,
                    String::new(),
                    format!("读取响应失败: {e}"),
                );
            }
        }
    }
    let body = String::from_utf8_lossy(&body_bytes).into_owned();
    let body = if truncated {
        format!("{body}\n[响应体超出 {FETCH_BODY_MAX_BYTES} 字节上限，已截断]")
    } else {
        body
    };
    (status, ok, headers_json, body, String::new())
}

/// rquickjs Error → AppError::Sandbox
fn js_err(e: rquickjs::Error) -> AppError {
    AppError::Sandbox(truncate_output(e.to_string()))
}

/// eval 错误映射：interrupt handler 触发的中断以 JS 异常形态抛出（QuickJS 内部
/// "InternalError: interrupted"）→ 超时语义；其余 JS 异常取异常消息，其他错误原样
fn eval_err_to_sandbox(ctx: &Ctx<'_>, e: rquickjs::Error) -> AppError {
    if matches!(e, rquickjs::Error::Exception) {
        let msg = ctx
            .catch()
            .into_object()
            .and_then(Exception::from_object)
            .and_then(|exc| exc.message())
            .unwrap_or_default();
        if msg.to_lowercase().contains("interrupt") {
            return AppError::Sandbox("执行超时".to_string());
        }
        return AppError::Sandbox(truncate_output(msg));
    }
    AppError::Sandbox(truncate_output(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 基础执行：console 捕获 + result 变量 JSON 化
    #[tokio::test]
    async fn test_run_basic_console_and_result() {
        let out = run("console.log('hello', 42)\nresult = { a: 1, b: [true, 'x'] }")
            .await
            .expect("run ok");
        assert_eq!(out.console.trim(), "hello 42");
        assert_eq!(
            out.result,
            Some(serde_json::json!({"a": 1, "b": [true, "x"]}))
        );
    }

    /// fetch 桥接：可调用且传输失败以 JS 异常形式可捕获。
    /// 用非法 URL 使 reqwest 在请求构建阶段即失败——CI/容器环境的透明代理会对任意
    /// HTTP 目标（含未监听端口与本机真实监听）返回合成响应，"连接失败"断言不确定；
    /// 非法 URL 不经过网络，任何环境下都确定抛错且走同一异常浮出路径。
    #[tokio::test]
    async fn test_run_fetch_error_catchable() {
        let code = r#"
            try {
                await fetch('http://[invalid-host');
                result = 'unexpected-ok';
            } catch (e) {
                result = 'caught';
            }
        "#;
        let out = run(code).await.expect("run ok");
        assert_eq!(out.result, Some(serde_json::json!("caught")));
    }

    /// 死循环：interrupt handler 在总超时内硬中断同步循环
    #[tokio::test]
    async fn test_run_infinite_loop_interrupted() {
        let start = std::time::Instant::now();
        let err = run("while (true) {}").await.expect_err("must timeout");
        assert!(matches!(err, AppError::Sandbox(ref m) if m.contains("超时")));
        assert!(
            start.elapsed() < Duration::from_millis(JS_TIMEOUT_MS + 3_000),
            "elapsed: {:?}",
            start.elapsed()
        );
    }

    /// 语法错误 → Sandbox 错误带摘要
    #[tokio::test]
    async fn test_run_syntax_error() {
        let err = run("function {").await.expect_err("must err");
        assert!(matches!(err, AppError::Sandbox(_)));
    }

    /// 运行时错误 → Sandbox 错误
    #[tokio::test]
    async fn test_run_runtime_error() {
        let err = run("null.x").await.expect_err("must err");
        assert!(matches!(err, AppError::Sandbox(_)));
    }
}

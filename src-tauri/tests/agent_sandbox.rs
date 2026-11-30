// 集成测试：ack 组端到端（工具入口 → 沙箱执行 → 白名单/收口语义）。
// 覆盖计划 004 步骤 08 验收清单中需要真实执行链路的条目；
// 单元级路径判定/预扫描逻辑在 whitelist.rs 内联测试中覆盖。

use fac_data_lib::agent::registry::{Scene, ToolRegistry};
use fac_data_lib::shared::error::AppError;
use fac_data_lib::shared::tool::ToolContext;
use serde_json::json;
use tempfile::tempdir;

/// 构造带临时 workspace 的 Ask 场景 registry + ToolContext
fn setup() -> (ToolRegistry, ToolContext, tempfile::TempDir) {
    let ws = tempdir().expect("tempdir");
    let ctx = ToolContext {
        workspace: ws.path().to_path_buf(),
        runtime_dir: ws.path().join("py-runtime"),
    };
    (ToolRegistry::build(Scene::Ask, Vec::new()).expect("build"), ctx, ws)
}

/// 端到端：run_python 在 workspace 内读写文件（相对路径按 workspace 解析 + 收口放行）
#[tokio::test]
async fn test_tool_run_python_workspace_file_roundtrip() {
    let (registry, ctx, ws) = setup();
    std::fs::write(ws.path().join("in.txt"), "hello").expect("write");
    let out = registry
        .execute(
            &ctx,
            "run_python",
            json!({"code": "result = open('in.txt').read()\nopen('out.txt', 'w').write('ok')\n"}),
        )
        .await
        .expect("run_python ok");
    assert!(out.text.contains("hello"));
    assert_eq!(
        std::fs::read_to_string(ws.path().join("out.txt")).expect("read"),
        "ok"
    );
}

/// 端到端：run_python 进程命令被审计钩子拦截，错误文本回传模型
#[tokio::test]
async fn test_tool_run_python_blocks_process() {
    let (registry, ctx, _ws) = setup();
    let err = registry
        .execute(&ctx, "run_python", json!({"code": "import subprocess\nsubprocess.run(['ls'])\n"}))
        .await
        .expect_err("must block");
    assert!(err.to_string().contains("进程操作"), "err: {err}");
}

/// 端到端：run_python 越出项目路径的文件访问被拒
#[tokio::test]
async fn test_tool_run_python_blocks_outside_file() {
    let (registry, ctx, _ws) = setup();
    let err = registry
        .execute(&ctx, "run_python", json!({"code": "open('/etc/passwd').read()"}))
        .await
        .expect_err("must block");
    assert!(err.to_string().contains("越出项目路径"), "err: {err}");
}

/// 端到端：run_python 白名单外第三方包 import 快速拒绝（首包空白名单）
#[tokio::test]
async fn test_tool_run_python_rejects_non_whitelisted_import() {
    let (registry, ctx, _ws) = setup();
    let err = registry
        .execute(&ctx, "run_python", json!({"code": "import requests\nprint(requests)"}))
        .await
        .expect_err("must reject");
    let msg = err.to_string();
    assert!(msg.contains("不在自动安装白名单") || msg.contains("No module named"), "err: {msg}");
}

/// 端到端：run_js 网络开放（fetch 可调用；请求失败以异常浮出且可捕获）。
/// 用非法 URL 保证确定性：透明代理环境会对任意 HTTP 目标（含未监听端口）返回合成
/// 响应导致 fetch 成功，连接失败断言不可靠；非法 URL 不经过网络，稳定抛错。
#[tokio::test]
async fn test_tool_run_js_fetch_catchable() {
    let (registry, ctx, _ws) = setup();
    let out = registry
        .execute(
            &ctx,
            "run_js",
            json!({"code": "try { await fetch('http://[invalid-host'); result = 'unexpected'; } catch (e) { result = 'caught'; }"}),
        )
        .await
        .expect("run_js ok");
    assert!(out.text.contains("caught"), "text: {}", out.text);
}

/// 端到端：run_js 死循环在超时内中断
#[tokio::test]
async fn test_tool_run_js_timeout() {
    let (registry, ctx, _ws) = setup();
    let err = registry
        .execute(&ctx, "run_js", json!({"code": "while (true) {}"}))
        .await
        .expect_err("must timeout");
    assert!(err.to_string().contains("超时"), "err: {err}");
}

/// 端到端：read_file 穿越拒绝 / write_file 落 outputs 并回 artifact
#[tokio::test]
async fn test_tool_file_tools_scope() {
    let (registry, ctx, _ws) = setup();
    let err = registry
        .execute(&ctx, "read_file", json!({"path": "../escape.txt"}))
        .await
        .expect_err("must fail");
    assert!(matches!(err, AppError::InvalidPath(_)));

    let out = registry
        .execute(&ctx, "write_file", json!({"filename": "note.md", "content": "# hi"}))
        .await
        .expect("write ok");
    assert_eq!(out.artifacts.len(), 1);
    assert_eq!(out.artifacts[0].path, ".fac/outputs/note.md");
}

/// 端到端：comment 注入覆盖 ack 工具（descriptions 层统一协议，含 20 字上限语义）
#[tokio::test]
async fn test_tool_descriptions_carry_comment() {
    let registry = ToolRegistry::build(Scene::Report, Vec::new()).expect("build");
    let mut checked = 0;
    for d in registry.descriptions() {
        let props = d
            .parameters
            .get("properties")
            .and_then(|p| p.as_object())
            .expect("schema properties");
        if props.is_empty() {
            continue; // 无参工具跳过
        }
        let comment = props
            .get("comment")
            .expect("每个带参工具应注入 comment 字段");
        assert_eq!(
            comment.get("type").and_then(|t| t.as_str()),
            Some("string"),
            "工具 {}: comment 类型应为 string",
            d.name
        );
        checked += 1;
    }
    assert!(checked >= 4, "至少覆盖 4 个工具（含 ack 组），实际 {checked}");
}

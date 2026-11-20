// tests/ext_mcp_adapter.rs：fake MCP channel → adapt → Tool 调用同构验证。
// 同构的最终证明是联测：MCP 工具经 adapt → registry 注册 → registry.execute 走通，
// 与 builtin 在同一执行路径上无任何分支（ADR-007「循环层无感知」的可执行验证）。

mod common;

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use fac_data_lib::agent::{Scene, ToolRegistry};
use fac_data_lib::ext::mcp::{adapt, McpToolChannel, McpToolDescriptor};
use fac_data_lib::shared::error::AppError;
use fac_data_lib::shared::tool::{Tool, ToolContext, ToolOutput};
use serde_json::{json, Value};

use common::test_workspace;

/// 测试内 FakeChannel：固定工具清单（echo/add），call_tool 返回确定性文本，
/// 并记录最近一次调用（name + args）供断言。
struct FakeChannel {
    calls: Mutex<Vec<(String, Value)>>,
    tools: Vec<McpToolDescriptor>,
}

impl FakeChannel {
    /// 两个工具：echo（回显文本）、add（两数相加）
    fn new() -> Self {
        FakeChannel {
            calls: Mutex::new(Vec::new()),
            tools: vec![
                McpToolDescriptor {
                    name: "mcp_echo".to_string(),
                    description: "回显入参文本".to_string(),
                    input_schema: json!({
                        "type": "object",
                        "properties": {"text": {"type": "string"}},
                        "required": ["text"]
                    }),
                },
                McpToolDescriptor {
                    name: "mcp_add".to_string(),
                    description: "两数相加".to_string(),
                    input_schema: json!({
                        "type": "object",
                        "properties": {"a": {"type": "number"}, "b": {"type": "number"}},
                        "required": ["a", "b"]
                    }),
                },
            ],
        }
    }

    fn last_call(&self) -> Option<(String, Value)> {
        self.calls.lock().expect("lock").last().cloned()
    }
}

#[async_trait]
impl McpToolChannel for FakeChannel {
    async fn list_tools(&self) -> Result<Vec<McpToolDescriptor>, AppError> {
        Ok(self.tools.clone())
    }

    async fn call_tool(&self, name: &str, args: Value) -> Result<String, AppError> {
        self.calls
            .lock()
            .expect("lock")
            .push((name.to_string(), args.clone()));
        match name {
            "mcp_echo" => Ok(format!("echo:{}", args["text"].as_str().unwrap_or(""))),
            "mcp_add" => {
                let a = args["a"].as_f64().unwrap_or(0.0);
                let b = args["b"].as_f64().unwrap_or(0.0);
                Ok(format!("{}", a + b))
            }
            _ => Err(AppError::Ext(format!("未知 MCP 工具: {name}"))),
        }
    }
}

/// adapt 返回的每个工具与 MCP 描述一一对应（数量/名称/描述/schema）
#[tokio::test]
async fn test_adapt_returns_one_tool_per_mcp_descriptor() {
    let tools = adapt(Arc::new(FakeChannel::new())).await.expect("adapt");
    assert_eq!(tools.len(), 2);
    let names: Vec<&str> = tools.iter().map(|t| t.desc().name.as_str()).collect();
    assert_eq!(names, vec!["mcp_echo", "mcp_add"]);
    let echo = &tools[0];
    assert_eq!(echo.desc().description, "回显入参文本");
    assert_eq!(echo.desc().parameters["properties"]["text"]["type"], "string");
}

/// 经 Tool::execute 调用：入参原样到 channel，文本回传 ToolOutput
#[tokio::test]
async fn test_adapted_tool_execute_forwards_args_to_channel() {
    let channel = Arc::new(FakeChannel::new());
    let tools = adapt(Arc::clone(&channel) as Arc<dyn McpToolChannel>).await.expect("adapt");
    let ws = test_workspace();
    let ctx = ToolContext {
        workspace: ws.path().to_path_buf(),
        runtime_dir: ws.path().join("py-runtime"),
    };
    let output: ToolOutput = tools[1]
        .execute(&ctx, json!({"a": 2, "b": 3}))
        .await
        .expect("execute");
    assert_eq!(output.text, "5");
    // 入参原样转发（ctx 不透传给 MCP server）
    let (name, args) = channel.last_call().expect("call recorded");
    assert_eq!(name, "mcp_add");
    assert_eq!(args, json!({"a": 2, "b": 3}));
}

/// 空 server（无工具清单）返回空 Vec，不视为错误
#[tokio::test]
async fn test_adapt_empty_server_returns_empty_vec() {
    struct EmptyChannel;
    #[async_trait]
    impl McpToolChannel for EmptyChannel {
        async fn list_tools(&self) -> Result<Vec<McpToolDescriptor>, AppError> {
            Ok(Vec::new())
        }
        async fn call_tool(&self, _name: &str, _args: Value) -> Result<String, AppError> {
            Err(AppError::Ext("no tools".to_string()))
        }
    }
    let tools = adapt(Arc::new(EmptyChannel)).await.expect("adapt");
    assert!(tools.is_empty());
}

/// 与 registry 联测：fake MCP 工具注册后经 registry.execute 调用成功——
/// 与 builtin 完全同构，零分支
#[tokio::test]
async fn test_adapted_tools_register_into_registry_and_execute() {
    let channel = Arc::new(FakeChannel::new());
    let extra: Vec<Arc<dyn Tool>> =
        adapt(Arc::clone(&channel) as Arc<dyn McpToolChannel>).await.expect("adapt");
    let registry = ToolRegistry::build(Scene::Ask, extra).expect("build");
    let ws = test_workspace();
    let ctx = ToolContext {
        workspace: ws.path().to_path_buf(),
        runtime_dir: ws.path().join("py-runtime"),
    };
    let output = registry
        .execute(&ctx, "mcp_add", json!({"a": 10, "b": 20}))
        .await
        .expect("execute via registry");
    assert_eq!(output.text, "30");
    let (name, args) = channel.last_call().expect("call recorded");
    assert_eq!(name, "mcp_add");
    assert_eq!(args, json!({"a": 10, "b": 20}));
}

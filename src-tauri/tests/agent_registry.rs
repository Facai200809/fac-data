// tests/agent_registry.rs：工具注册表装配 / 冲突覆盖 / 工具执行全链路集成测试。
// registry 链路跨 agent/data/analysis/shared 四模块，按 test-rule 归口 src-tauri/tests/。

mod common;

use std::sync::{Arc, OnceLock};

use async_trait::async_trait;
use fac_data_lib::agent::{Scene, ToolRegistry};
use fac_data_lib::shared::error::AppError;
use fac_data_lib::shared::tool::{Tool, ToolContext, ToolDesc, ToolOutput};
use serde_json::{json, Value};

use common::test_workspace;

/// 构造一个外部 fake 工具（固定名字与返回文本），用于覆盖与执行验证
struct EchoTool {
    name: String,
    desc: OnceLock<ToolDesc>,
}

impl EchoTool {
    fn new(name: &str) -> Self {
        EchoTool {
            name: name.to_string(),
            desc: OnceLock::new(),
        }
    }
}

#[async_trait]
impl Tool for EchoTool {
    fn desc(&self) -> &ToolDesc {
        self.desc.get_or_init(|| ToolDesc {
            name: self.name.clone(),
            description: "外部 echo 工具".to_string(),
            parameters: json!({"type": "object"}),
        })
    }

    async fn execute(&self, _ctx: &ToolContext, _args: Value) -> Result<ToolOutput, AppError> {
        Ok(ToolOutput::text_only(format!("echo:{}", self.name)))
    }
}

/// Ask 场景装配 = 数据接入组 + 分析组，无产物组
#[test]
fn test_registry_scene_ask_contains_data_and_analysis_tools() {
    let registry = ToolRegistry::build(Scene::Ask, Vec::new()).expect("build");
    let names: Vec<String> = registry
        .descriptions()
        .into_iter()
        .map(|d| d.name)
        .collect();
    for name in ["list_datasources", "inspect_schema", "preview_data", "query_data", "describe_stats", "gen_chart_config"] {
        assert!(names.contains(&name.to_string()), "Ask 场景缺少工具 {name}");
    }
    assert!(!names.iter().any(|n| n == "save_artifact"), "Ask 场景不应有产物组");
    // ack 组三场景全注册（沙箱已启用，2026-11-19 用户决策）
    for name in ["read_file", "write_file", "run_js", "run_python"] {
        assert!(names.contains(&name.to_string()), "Ask 场景缺少 ack 工具 {name}");
    }
}

/// Report 场景追加产物组
#[test]
fn test_registry_scene_report_appends_output_tools() {
    let registry = ToolRegistry::build(Scene::Report, Vec::new()).expect("build");
    let names: Vec<String> = registry
        .descriptions()
        .into_iter()
        .map(|d| d.name)
        .collect();
    assert!(names.iter().any(|n| n == "save_artifact"), "Report 场景应含 save_artifact");
    assert!(names.iter().any(|n| n == "query_data"), "Report 场景应含数据组");
}

/// Dashboard 场景与 Report 一致（含产物组）
#[test]
fn test_registry_scene_dashboard_appends_output_tools() {
    let registry = ToolRegistry::build(Scene::Dashboard, Vec::new()).expect("build");
    let names: Vec<String> = registry
        .descriptions()
        .into_iter()
        .map(|d| d.name)
        .collect();
    assert!(names.iter().any(|n| n == "save_artifact"));
}

/// 外部同名工具覆盖 builtin（外部优先），descriptions 反映新工具
#[test]
fn test_registry_extra_tool_overrides_builtin_on_name_clash() {
    let extra: Vec<Arc<dyn Tool>> = vec![Arc::new(EchoTool::new("query_data"))];
    let registry = ToolRegistry::build(Scene::Ask, extra).expect("build");
    let descriptions = registry.descriptions();
    let query = descriptions
        .iter()
        .find(|d| d.name == "query_data")
        .expect("query_data 存在");
    assert_eq!(query.description, "外部 echo 工具", "外部来源覆盖 builtin");
    // Ask 场景：数据组 4 + 分析组 2 + ack 组 4 = 10
    assert_eq!(descriptions.len(), 10, "覆盖不新增条目");
}

/// 未知工具名 → InvalidArgs
#[tokio::test]
async fn test_registry_execute_unknown_tool_returns_invalid_args() {
    let registry = ToolRegistry::build(Scene::Ask, Vec::new()).expect("build");
    let ws = test_workspace();
    let ctx = ToolContext {
        workspace: ws.path().to_path_buf(),
        runtime_dir: ws.path().join("py-runtime"),
    };
    let err = registry
        .execute(&ctx, "no_such_tool", json!({}))
        .await
        .expect_err("must fail");
    assert!(matches!(err, AppError::InvalidArgs(_)));
}

/// 经 registry 执行 query_data 全链路（真实 csv fixture）
#[tokio::test]
async fn test_registry_execute_query_data_end_to_end() {
    let registry = ToolRegistry::build(Scene::Ask, Vec::new()).expect("build");
    let ws = test_workspace();
    let ctx = ToolContext {
        workspace: ws.path().to_path_buf(),
        runtime_dir: ws.path().join("py-runtime"),
    };
    let output = registry
        .execute(
            &ctx,
            "query_data",
            json!({
                "sourceId": "sales.csv",
                "filters": [{"column": "region", "op": "eq", "value": "华东"}],
                "orderBy": {"column": "amount", "desc": true},
                "limit": 10,
                "offset": 0
            }),
        )
        .await
        .expect("execute");
    let parsed: Value = serde_json::from_str(&output.text).expect("parse");
    assert_eq!(parsed["totalMatched"], json!(2));
    // amount 降序：300 在前（CSV 列嗅探为 float，序列化 300.0）
    assert_eq!(parsed["rows"][0]["amount"], json!(300.0));
    assert_eq!(parsed["rows"][0]["region"], json!("华东"));
    assert_eq!(parsed["truncated"], json!(false));
}

/// save_artifact 落盘 .facadata/outputs/ 并回传 ArtifactRef（Report 场景装配）
#[tokio::test]
async fn test_registry_execute_save_artifact_writes_outputs_dir() {
    let registry = ToolRegistry::build(Scene::Report, Vec::new()).expect("build");
    let ws = test_workspace();
    let ctx = ToolContext {
        workspace: ws.path().to_path_buf(),
        runtime_dir: ws.path().join("py-runtime"),
    };
    let output = registry
        .execute(
            &ctx,
            "save_artifact",
            json!({"filename": "weekly.md", "content": "# 周报", "kind": "report"}),
        )
        .await
        .expect("execute");
    let saved = ws.path().join(".facadata").join("outputs").join("weekly.md");
    assert_eq!(std::fs::read_to_string(&saved).expect("read"), "# 周报");
    assert_eq!(output.artifacts.len(), 1);
    assert_eq!(output.artifacts[0].path, ".facadata/outputs/weekly.md");
}

/// 覆盖后的工具走 registry.execute 与 builtin 同一入口（覆盖生效的执行面验证）
#[tokio::test]
async fn test_registry_execute_overridden_tool() {
    let extra: Vec<Arc<dyn Tool>> = vec![Arc::new(EchoTool::new("query_data"))];
    let registry = ToolRegistry::build(Scene::Ask, extra).expect("build");
    let ws = test_workspace();
    let ctx = ToolContext {
        workspace: ws.path().to_path_buf(),
        runtime_dir: ws.path().join("py-runtime"),
    };
    let output = registry
        .execute(&ctx, "query_data", json!({}))
        .await
        .expect("execute");
    assert_eq!(output.text, "echo:query_data");
}

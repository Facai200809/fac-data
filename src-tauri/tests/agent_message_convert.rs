// tests/agent_message_convert.rs：AgentMessage ↔ genai 互转 + load_context 历史重建集成测试。
// 覆盖：三类消息的 genai 投影、tool_calls JSON 解析容错、历史重建按 role 投影与跳过规则。

use fac_data_lib::agent::message::{AgentMessage, ToolCall};
use fac_data_lib::shared::dto::chat::{CreateConversationInput, CreateProjectInput};
use fac_data_lib::store::service::{self, message as message_service};
use genai::chat::ChatRole as GenaiRole;
use sea_orm::DatabaseConnection;
use sea_orm_migration::MigratorTrait;

/// 共享 fixture：内存 SQLite（cache=shared 保证迁移与查询同库）+ 项目 + 会话
async fn fixture() -> (DatabaseConnection, String) {
    let db = sea_orm::Database::connect("sqlite::memory:?cache=shared").await.expect("连接");
    fac_data_lib::store::migration::Migrator::up(&db, None).await.expect("迁移");
    let project = service::project::create(
        &db,
        CreateProjectInput { path: "/tmp/demo-convert".into(), name: None },
    )
    .await
    .expect("创建项目");
    let conv = service::conversation::create(&db, CreateConversationInput { project_id: project.id, title: None })
        .await
        .expect("创建会话");
    (db, conv.id)
}

/// User → genai user 文本消息
#[test]
fn test_user_message_maps_to_genai_user() {
    let msg = AgentMessage::User("分析销售数据".to_string());
    let gen_msg = msg.to_genai();
    assert!(matches!(gen_msg.role, GenaiRole::User));
    assert_eq!(gen_msg.content.first_text(), Some("分析销售数据"));
}

/// Assistant 纯文本（无 tool_calls）→ genai assistant 文本消息
#[test]
fn test_assistant_text_only_maps_to_genai_assistant() {
    let msg = AgentMessage::Assistant { content: "结论是...".to_string(), tool_calls: vec![] };
    let gen_msg = msg.to_genai();
    assert!(matches!(gen_msg.role, GenaiRole::Assistant));
    assert_eq!(gen_msg.content.first_text(), Some("结论是..."));
    assert!(gen_msg.content.tool_calls().is_empty(), "无调用时不应有 ToolCall 分片");
}

/// Assistant 含 tool_calls（content 可为空串）→ genai assistant + ToolCall 分片
#[test]
fn test_assistant_with_tool_calls_maps_to_genai_tool_call_parts() {
    let msg = AgentMessage::Assistant {
        content: String::new(),
        tool_calls: vec![ToolCall {
            id: "call_1".into(),
            name: "preview_data".into(),
            args: serde_json::json!({ "limit": 5 }),
        }],
    };
    let gen_msg = msg.to_genai();
    let calls = gen_msg.content.tool_calls();
    assert_eq!(calls.len(), 1, "ToolCall 分片应存在");
    assert_eq!(calls[0].fn_name, "preview_data");
    assert_eq!(calls[0].fn_arguments, serde_json::json!({ "limit": 5 }));

    // 有文本 + 有调用：Text 分片与 ToolCall 分片并存
    let msg = AgentMessage::Assistant {
        content: "先看数据".to_string(),
        tool_calls: vec![ToolCall {
            id: "call_2".into(),
            name: "query_data".into(),
            args: serde_json::json!({}),
        }],
    };
    let gen_msg = msg.to_genai();
    assert_eq!(gen_msg.content.first_text(), Some("先看数据"));
    assert_eq!(gen_msg.content.tool_calls().len(), 1);
}

/// ToolResult → genai tool 消息（ToolResponse 关联 call_id）
#[test]
fn test_tool_result_maps_to_genai_tool_message() {
    let msg = AgentMessage::ToolResult { call_id: "call_9".into(), text: "查询结果".to_string() };
    let gen_msg = msg.to_genai();
    assert!(matches!(gen_msg.role, GenaiRole::Tool));
    assert_eq!(gen_msg.content.into_tool_responses()[0].call_id, "call_9");
}

/// 历史重建：user / assistant(tool_calls JSON) / tool 三类按 role 投影，seq 升序
#[tokio::test]
async fn test_load_context_rebuilds_history_by_role() {
    let (db, conv_id) = fixture().await;
    message_service::append_user_message(&db, &conv_id, "问题").await.expect("user");
    let calls_json = serde_json::json!([
        { "id": "call_1", "name": "preview_data", "args": { "limit": 5 } }
    ]);
    message_service::append_assistant_message(&db, &conv_id, "", Some(calls_json), None).await.expect("assistant");
    message_service::append_tool_message(&db, &conv_id, "call_1", "观察结果").await.expect("tool");

    let ctx = fac_data_lib::agent::message::load_context(&db, &conv_id).await.expect("载入");
    assert_eq!(ctx.len(), 3, "三类消息均应投影");
    match (&ctx[0], &ctx[1], &ctx[2]) {
        (AgentMessage::User(u), AgentMessage::Assistant { content, tool_calls }, AgentMessage::ToolResult { call_id, text }) => {
            assert_eq!(u, "问题");
            assert_eq!(content, "");
            assert_eq!(tool_calls.len(), 1);
            assert_eq!(tool_calls[0].name, "preview_data");
            assert_eq!(tool_calls[0].args, serde_json::json!({ "limit": 5 }));
            assert_eq!(call_id, "call_1");
            assert_eq!(text, "观察结果");
        }
        _ => panic!("投影顺序或类型不符"),
    }
}

/// 历史容错：tool_calls JSON 解析失败只丢 tool_calls 保留 content；tool 缺 call_id 跳过
#[tokio::test]
async fn test_load_context_tolerates_broken_records() {
    let (db, conv_id) = fixture().await;
    // tool_calls 为非法形状（数组项缺 id/name 字段）→ 解析失败跳过该数组
    message_service::append_assistant_message(&db, &conv_id, "文本保留", Some(serde_json::json!(["broken"])), None)
        .await
        .expect("assistant");
    message_service::append_tool_message(&db, &conv_id, "call_x", "观察").await.expect("tool");

    let ctx = fac_data_lib::agent::message::load_context(&db, &conv_id).await.expect("载入");
    // assistant（tool_calls 丢弃、content 保留）+ tool 正常投影
    assert_eq!(ctx.len(), 2);
    match &ctx[0] {
        AgentMessage::Assistant { content, tool_calls } => {
            assert_eq!(content, "文本保留", "content 不应被丢弃");
            assert!(tool_calls.is_empty(), "解析失败的 tool_calls 应跳过");
        }
        _ => panic!("首条应为 Assistant"),
    }
}

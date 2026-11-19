// tests/agent_loop_guard.rs：LoopGuard 死循环检测守护器集成测试。
// 覆盖：信号判定（三信号共判）、修正注入、基线重置、兜底终止。

use fac_data_lib::agent::loop_guard::{CORRECTION_PROMPT, LoopGuard, MAX_CORRECTIONS};
use fac_data_lib::agent::message::{AgentMessage, ToolCall};
use serde_json::json;

/// 构造 assistant（含 tool_calls）+ tool 观察两条消息的执行轮
fn round(call_id: &str, name: &str, args: serde_json::Value, observe: &str) -> Vec<AgentMessage> {
    vec![
        AgentMessage::Assistant {
            content: String::new(),
            tool_calls: vec![ToolCall { id: call_id.to_string(), name: name.to_string(), args }],
        },
        AgentMessage::ToolResult { call_id: call_id.to_string(), text: observe.to_string() },
    ]
}

/// 未达检测轮次不触发；20 的倍数轮触发
#[test]
fn test_should_detect_every_20_steps() {
    let guard = LoopGuard::new();
    assert!(!guard.should_detect(1));
    assert!(!guard.should_detect(19));
    assert!(guard.should_detect(20));
    assert!(guard.should_detect(40));
    assert!(!guard.should_detect(0), "step 从 1 计");
}

/// 正常任务（观察内容持续变化 / 上下文持续增长）不判定死循环
#[test]
fn test_detect_returns_none_when_progressing() {
    let mut guard = LoopGuard::new();
    let mut messages: Vec<AgentMessage> = vec![AgentMessage::User("分析销售数据".into())];
    for i in 1..=30 {
        messages.extend(round(
            &format!("call_{i}"),
            "query_data",
            json!({ "limit": i }),
            &format!("第 {i} 行查询结果 ..."),
        ));
        guard.observe(&messages);
    }
    assert_eq!(guard.detect(&messages), None, "参数与观察均在变化，不应判定");
}

/// 同参同观察连续重复且上下文无增量 → 判定并返回修正提示词
#[test]
fn test_detect_returns_correction_when_stuck() {
    let mut guard = LoopGuard::new();
    let mut messages: Vec<AgentMessage> = vec![AgentMessage::User("分析销售数据".into())];
    // 3 轮完全相同的调用与观察（模拟 LLM 键序不稳定：每轮键序不同但归一化后相同）
    let same_args = json!({ "limit": 10, "offset": 0 });
    for i in 1..=30 {
        let args = if i % 2 == 0 {
            json!({ "offset": 0, "limit": 10 })
        } else {
            same_args.clone()
        };
        messages.extend(round("call_same", "preview_data", args, "同名观察结果"));
        guard.observe(&messages);
    }
    assert_eq!(guard.detect(&messages), Some(CORRECTION_PROMPT), "三信号共判应命中");
}

/// 修正注入 + reset 后：基线重建，短暂重复不再立即判定
#[test]
fn test_reset_rebuilds_baseline_and_counts_corrections() {
    let mut guard = LoopGuard::new();
    let mut messages: Vec<AgentMessage> = vec![AgentMessage::User("分析销售数据".into())];
    for _ in 1..=30 {
        messages.extend(round("c", "preview_data", json!({"x": 1}), "观察"));
        guard.observe(&messages);
    }
    assert_eq!(guard.detect(&messages), Some(CORRECTION_PROMPT));
    assert!(!guard.should_terminate(), "首次判定尚未达兜底");

    // 注入修正（进上下文）后 reset：corrections 累计为 1，基线重建
    messages.push(AgentMessage::User(CORRECTION_PROMPT.to_string()));
    guard.reset(&messages);
    assert_eq!(guard.detect(&messages), None, "reset 后未重新累计，不应判定");

    // reset 后继续同样的重复：仍需重新累计到阈值才判定
    for _ in 0..29 {
        messages.extend(round("c", "preview_data", json!({"x": 1}), "观察"));
        guard.observe(&messages);
    }
    assert_eq!(guard.detect(&messages), Some(CORRECTION_PROMPT));
    assert!(!guard.should_terminate());

    // 第二次 reset（corrections = 2）仍未达兜底；第三次（= MAX_CORRECTIONS）触发
    messages.push(AgentMessage::User(CORRECTION_PROMPT.to_string()));
    guard.reset(&messages);
    assert!(!guard.should_terminate());
    messages.push(AgentMessage::User(CORRECTION_PROMPT.to_string()));
    guard.reset(&messages);
    assert!(guard.should_terminate(), "连续 {MAX_CORRECTIONS} 次修正应兜底终止");
}

/// 单信号不满足不算死循环：调用重复但观察在变（换参数段）
#[test]
fn test_detect_requires_all_signals() {
    let mut guard = LoopGuard::new();
    let mut messages: Vec<AgentMessage> = vec![AgentMessage::User("q".into())];
    // 同一调用指纹反复出现，但观察结果每次不同
    for i in 1..=30 {
        messages.extend(round("c", "preview_data", json!({"limit": 5}), &format!("obs-{i}-####")));
        guard.observe(&messages);
    }
    assert_eq!(guard.detect(&messages), None, "观察哈希信号不满足，不判定");
}

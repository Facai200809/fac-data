// shared/scene.rs：会话场景枚举（ADR-008）。
// 职责：三场景 = 同一 ReAct 循环 + 不同工具集与系统提示；
//       从 agent::registry 下沉到 shared——IPC 入参（dto::react_loop）与工具装配（agent registry）
//       共用同一类型，避免"字符串 DTO + agent 层转换"的双份定义。

use serde::{Deserialize, Serialize};

/// 会话场景（ADR-008：三场景 = 同一循环 + 不同工具集与系统提示）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Scene {
    /// AI 问数
    Ask,
    /// AI 出看板
    Dashboard,
    /// AI 出报表
    Report,
}

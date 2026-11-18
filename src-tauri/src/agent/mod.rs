// agent 模块：ReAct + Loop 智能体核心
// 职责：AI 问数 / AI 出看板 / AI 出报表与报告的调度中枢
// 约束：可依赖 data / analysis / store / ext / shared；禁止依赖 app

pub mod registry;
pub mod tools;

pub use registry::{Scene, ToolRegistry};

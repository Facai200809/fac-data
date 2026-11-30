// agent 模块：ReAct + Loop 智能体核心
// 职责：AI 问数 / AI 出看板 / AI 出报表与报告的调度中枢
// 约束：可依赖 data / analysis / store / ext / shared；禁止依赖 app
//       （循环事件出口为 Arc<dyn Fn(AgentEvent)> 回调，tauri emit 接线归 app）

pub mod data_gw;
pub mod loop_guard;
pub mod message;
pub mod prompts;
pub mod provider;
pub mod react_loop;
pub mod registry;
pub mod sandbox;
pub mod title;
pub mod tools;

pub use react_loop::{LoopDeps, LoopRequest, run_loop};
pub use registry::{Scene, ToolRegistry};

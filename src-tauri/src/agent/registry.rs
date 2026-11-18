// agent/registry.rs：工具注册表（ADR-007 汇聚点）。
// 职责：维护工具名 → Tool 映射，按场景装配 builtin 子集，接受外部来源（MCP 等）注册；
//       重名覆盖语义 = 后注册者（外部来源）优先，覆盖时 warn 记录可追溯（计划 07 要点 1）。

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::Value;

use crate::agent::tools::builtin_tools;
use crate::shared::error::AppError;
use crate::shared::tool::{Tool, ToolContext, ToolDesc, ToolOutput};

/// 会话场景（ADR-008：三场景 = 同一循环 + 不同工具集与系统提示）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scene {
    Ask,
    Dashboard,
    Report,
}

/// 场景 → builtin 工具组（ADR-007：问数 = 数据接入组 + 分析组；看板/报表追加产物组）。
/// ack 组不进任何场景（沙箱未启用，见 plan 07 要点 2）。
pub struct ToolRegistry {
    tools: BTreeMap<String, Arc<dyn Tool>>,
}

impl ToolRegistry {
    /// 场景装配：注册 builtin 子集，再注册 extra（MCP 等外部来源）。
    /// 装配完成即只读；循环每轮经 descriptions()/execute() 访问。
    pub fn build(scene: Scene, extra: Vec<Arc<dyn Tool>>) -> Result<ToolRegistry, AppError> {
        let mut registry = ToolRegistry {
            tools: BTreeMap::new(),
        };
        for tool in builtin_tools(scene) {
            registry.register(tool)?;
        }
        for tool in extra {
            registry.register(tool)?;
        }
        Ok(registry)
    }

    /// 注册工具：重名时**后注册者覆盖**（外部来源优先，ADR-007 冲突语义），
    /// 覆盖发生时 tracing::warn! 记录新旧描述便于追溯。
    pub fn register(&mut self, tool: Arc<dyn Tool>) -> Result<(), AppError> {
        let desc = tool.desc();
        if desc.name.is_empty() {
            return Err(AppError::InvalidArgs("工具名不能为空".to_string()));
        }
        if let Some(old) = self.tools.get(&desc.name) {
            tracing::warn!(
                tool = %desc.name,
                old_description = %old.desc().description,
                new_description = %desc.description,
                "工具重名覆盖：后注册者生效"
            );
        }
        self.tools.insert(desc.name.clone(), tool);
        Ok(())
    }

    /// 全部工具描述（给模型协议用；BTreeMap 保证输出顺序稳定）
    pub fn descriptions(&self) -> Vec<ToolDesc> {
        self.tools.values().map(|t| t.desc().clone()).collect()
    }

    /// 按名取工具
    pub fn get(&self, name: &str) -> Option<&Arc<dyn Tool>> {
        self.tools.get(name)
    }

    /// 统一执行入口：未知工具名 → `AppError::InvalidArgs`（循环层回传模型自纠）；
    /// 命中工具的失败以 Err 返回，由调用方决定降级策略。
    pub async fn execute(
        &self,
        ctx: &ToolContext,
        name: &str,
        args: Value,
    ) -> Result<ToolOutput, AppError> {
        let tool = self
            .get(name)
            .ok_or_else(|| AppError::InvalidArgs(format!("未知工具: {name}")))?;
        tool.execute(ctx, args).await
    }
}

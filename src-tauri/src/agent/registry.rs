// agent/registry.rs：工具注册表（ADR-007 汇聚点）。
// 职责：维护工具名 → Tool 映射，按场景装配 builtin 子集，接受外部来源（MCP 等）注册；
//       重名覆盖语义 = 后注册者（外部来源）优先，覆盖时 warn 记录可追溯（计划 07 要点 1）。

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::Value;

use crate::agent::tools::builtin_tools;
use crate::shared::error::AppError;
use crate::shared::tool::{Tool, ToolContext, ToolDesc, ToolOutput};

/// 会话场景（ADR-008）：从 shared::scene 下沉共用（IPC 入参与工具装配同一类型）
pub use crate::shared::scene::Scene;

/// 协议层统一注入：为所有工具入参 schema 加 comment 字段（一句话说明调用动机）。
/// schema required 标记必填（引导模型每次调用都写明理由）；执行层不校验该字段
/// （实际非必填：缺省不影响执行，多余字段被工具参数读取天然忽略）。
/// 非 object 形状的 schema（防御性）原样返回不注入。
fn with_comment_field(mut desc: ToolDesc) -> ToolDesc {
    if let Some(obj) = desc.parameters.as_object_mut() {
        let props = obj
            .entry("properties".to_string())
            .or_insert_with(|| Value::Object(serde_json::Map::new()));
        if let Some(props_obj) = props.as_object_mut() {
            props_obj.insert(
                "comment".to_string(),
                serde_json::json!({
                    "type": "string",
                    "maxLength": 20,
                    "description": "必填：一句话（20 字以内）说明为什么调用此工具、期望达成什么"
                }),
            );
        }
        let required = obj
            .entry("required".to_string())
            .or_insert_with(|| Value::Array(Vec::new()));
        if let Some(arr) = required.as_array_mut() {
            if !arr.iter().any(|v| v == "comment") {
                arr.push(Value::String("comment".to_string()));
            }
        }
    }
    desc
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

    /// 全部工具描述（给模型协议用；BTreeMap 保证输出顺序稳定）。
    /// 协议出口统一注入 comment 字段（见 with_comment_field）
    pub fn descriptions(&self) -> Vec<ToolDesc> {
        self.tools.values().map(|t| with_comment_field(t.desc().clone())).collect()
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// descriptions 协议出口统一注入 comment：每个工具 properties 有定义、required 含 comment
    #[test]
    fn test_descriptions_inject_comment_field() {
        let registry = ToolRegistry::build(Scene::Ask, vec![]).expect("装配问数场景");
        let descs = registry.descriptions();
        assert!(!descs.is_empty(), "问数场景应有工具");
        for d in &descs {
            let obj = d.parameters.as_object().expect("object schema");
            assert_eq!(obj["properties"]["comment"]["type"], "string", "{} 有 comment 定义", d.name);
            assert_eq!(obj["properties"]["comment"]["maxLength"], 20, "{} comment 限 20 字", d.name);
            let required = obj["required"].as_array().expect("required 数组存在");
            assert!(
                required.iter().any(|v| v == "comment"),
                "{} 的 required 应含 comment（提示词必填）",
                d.name
            );
        }
    }

    /// 非 object 形状的 schema 原样返回（防御分支不注入）
    #[test]
    fn test_comment_injection_skips_non_object_schema() {
        let desc = with_comment_field(ToolDesc {
            name: "odd".into(),
            description: "非 object schema 工具".into(),
            parameters: json!(true),
        });
        assert_eq!(desc.parameters, json!(true));
    }
}

// agent/tools/mod.rs：builtin 工具组装入口。
// 职责：登记各工具组子模块，按场景返回 builtin 工具子集（registry 调用）；
//       工具是薄包装（schema 声明 + 入参校验 + 调 data/analysis 公开 API + 结果序列化），
//       零业务逻辑，脱离循环可单测（ADR-007 正面后果）。

pub mod ack_tools;
pub mod analysis_tools;
pub mod data_tools;
pub mod output_tools;

use std::sync::{Arc, OnceLock};

use serde_json::Value;

use crate::agent::registry::Scene;
use crate::shared::tool::{Tool, ToolDesc};

/// 懒初始化静态工具描述：JSON Schema 直接写字面量，schema 即文档
/// （ADR-007 负面后果缓解：声明成本一次性）。同一工具多次调用返回同一实例。
pub(crate) fn static_desc<'a>(
    lock: &'a OnceLock<ToolDesc>,
    name: &str,
    description: &str,
    parameters: Value,
) -> &'a ToolDesc {
    lock.get_or_init(|| ToolDesc {
        name: name.to_string(),
        description: description.to_string(),
        parameters,
    })
}

/// 场景 → builtin 工具子集（ADR-007：问数 = 数据接入组 + 分析组；看板/报表 = 追加产物组；
/// ack 组三场景全注册——沙箱已启用，长尾任务（清洗/转换/临时计算）在问数中同样出现，
/// 2026-11-19 用户决策）
pub fn builtin_tools(scene: Scene) -> Vec<Arc<dyn Tool>> {
    let mut tools: Vec<Arc<dyn Tool>> = vec![
        Arc::new(data_tools::ListDatasourcesTool),
        Arc::new(data_tools::InspectSchemaTool),
        Arc::new(data_tools::PreviewDataTool),
        Arc::new(data_tools::QueryDataTool),
        Arc::new(analysis_tools::DescribeStatsTool),
        Arc::new(analysis_tools::GenChartConfigTool),
        Arc::new(ack_tools::ReadFileTool),
        Arc::new(ack_tools::WriteFileTool),
        Arc::new(ack_tools::RunJsTool),
        Arc::new(ack_tools::RunPythonTool),
    ];
    if matches!(scene, Scene::Dashboard | Scene::Report) {
        tools.push(Arc::new(output_tools::SaveArtifactTool));
    }
    tools
}

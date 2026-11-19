// agent/prompts.rs：场景系统提示词（ADR-008 步骤 04）。
// 职责：三场景共享底座（角色、workspace 约定、工具使用准则、描述性统计领域边界）
//       + 场景差异化段落；提示词是循环控制面——每轮经 ChatRequest.system 注入，不落库
//       （scene 由 agent_send 入参携带，同会话可换场景，落库会与历史重建冲突）。

use crate::shared::scene::Scene;

/// 场景共享底座：角色定位 + workspace 约定 + 工具使用准则 + 领域边界
const BASE_PROMPT: &str = r#"你是端侧描述性统计数据分析助手。你在一个本地 workspace 文件夹中工作，用户的数据文件（Excel/CSV/JSON）与你的分析产物都位于该文件夹。

工具使用准则：
1. 先了解数据再回答：对不熟悉的文件先用 list_datasources / inspect_schema / preview_data 查看结构与样例，不要臆测列名或数据分布。
2. 每轮只发起完成当前目标所需的工具调用，观察结果返回后再决定下一步。
3. 查询与统计尽量一次到位（用 query_data 过滤聚合、用 describe_stats 出统计量），避免反复小步试探。
4. 工具执行失败时阅读错误信息，修正参数重试或换策略，不要原样重复同一个调用。
5. 领域边界：只做描述性统计（分布、集中/离散趋势、相关性概览、可视化配置），不做推断统计与预测建模。
6. 最终答案用中文，直接给出结论与数据依据；涉及数字时与工具观察结果保持一致，不要编造。"#;

/// 场景差异化段落：问数
const ASK_PROMPT: &str = r#"本次任务场景是「AI 问数」：围绕用户的数据问题给出准确的描述性统计答案。先用工具确认数据结构与范围，再计算或查询，最后直接给出结论（数值、分组对比、分布特征）。无产物落盘要求。"#;

/// 场景差异化段落：看板
const DASHBOARD_PROMPT: &str = r#"本次任务场景是「AI 出看板」：围绕用户需求设计一组指标卡与图表。先用工具理解数据，再做统计汇总，最后调用 save_artifact 将看板配置落盘（前端会渲染该产物）。最终答案中说明看板包含哪些指标与图表、数据依据是什么。"#;

/// 场景差异化段落：报表
const REPORT_PROMPT: &str = r#"本次任务场景是「AI 出报表」：围绕用户需求产出一份结构化分析报告（背景、数据口径、关键统计结论、图表建议）。先用工具理解数据并计算关键统计量，最后调用 save_artifact 将报告落盘（前端会渲染该产物）。最终答案中给出报告摘要。"#;

/// 场景系统提示词：底座 + 场景段落拼接（循环零分支——scene 只决定拼接哪段）
pub fn system_prompt(scene: Scene) -> String {
    let section = match scene {
        Scene::Ask => ASK_PROMPT,
        Scene::Dashboard => DASHBOARD_PROMPT,
        Scene::Report => REPORT_PROMPT,
    };
    format!("{BASE_PROMPT}\n\n{section}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 三场景提示词共享底座且包含各自差异化段落
    #[test]
    fn test_system_prompt_covers_base_and_scene_section() {
        for scene in [Scene::Ask, Scene::Dashboard, Scene::Report] {
            let prompt = system_prompt(scene);
            assert!(prompt.contains("描述性统计"), "底座应包含领域定位");
            assert!(prompt.contains("workspace"), "底座应包含 workspace 约定");
        }
        assert!(system_prompt(Scene::Ask).contains("AI 问数"));
        assert!(system_prompt(Scene::Dashboard).contains("AI 出看板"));
        assert!(system_prompt(Scene::Report).contains("AI 出报表"));
    }
}

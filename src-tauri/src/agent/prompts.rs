// agent/prompts.rs：场景系统提示词（ADR-008 步骤 04 / ADR-011 步骤 07）。
// 职责：三场景共享底座（角色、workspace 约定、工具使用准则、描述性统计领域边界）
//       + 场景差异化段落 + 项目数据目录摘要（manifest 裁剪，省首轮 list_datasources 往返）；
//       提示词是循环控制面——每轮经 ChatRequest.system 注入，不落库
//       （scene 由 agent_send 入参携带，同会话可换场景，落库会与历史重建冲突）。

use crate::data::{Manifest, READ_QUERY_MAX_ROWS};
use crate::shared::scene::Scene;

/// 系统提示词中 manifest 摘要的表数上限：超过则仅列名 + 行数（控制 token 预算）
const MANIFEST_SUMMARY_MAX_TABLES: usize = 50;

/// 场景共享底座：角色定位 + workspace 约定 + 工具使用准则 + 领域边界
const BASE_PROMPT: &str = r#"你是端侧描述性统计数据分析助手。你在一个本地 workspace 文件夹中工作，用户的数据以表的形式注册在项目 .fac 数据库中（DuckDB 单一事实源），你的分析产物都位于该文件夹。

工具使用准则：
1. 先了解数据再回答：项目数据目录已在下方列出；对不熟悉的表先用 inspect_schema 确认列类型，或用 sql_query 采样，不要臆测列名或数据分布。
2. 每轮只发起完成当前目标所需的工具调用，观察结果返回后再决定下一步。
3. 查询与统计尽量一次到位（用 sql_query 直接写 SELECT 过滤聚合、用 describe_stats 出统计量），避免反复小步试探。
4. sql_query 是只读通道：所有表物理不可写，仅接受 SELECT/WITH/DESCRIBE/SHOW/PRAGMA 开头的语句；结果超过 10000 行自动截断，用 LIMIT/聚合控制结果规模。
5. 用户提到 workspace 内的数据文件时，可用 import_data 把文件导入为表（仅限 workspace 内文件），再用 sql_query 分析。
6. 工具执行失败时阅读错误信息，修正参数重试或换策略，不要原样重复同一个调用。
7. 领域边界：只做描述性统计（分布、集中/离散趋势、相关性概览、可视化配置），不做推断统计与预测建模。
8. 最终答案用中文，直接给出结论与数据依据；涉及数字时与工具观察结果保持一致，不要编造。"#;

/// 场景差异化段落：问数
const ASK_PROMPT: &str = r#"本次任务场景是「AI 问数」：围绕用户的数据问题给出准确的描述性统计答案。先用工具确认数据结构与范围，再计算或查询，最后直接给出结论（数值、分组对比、分布特征）。无产物落盘要求。"#;

/// 场景差异化段落：看板
const DASHBOARD_PROMPT: &str = r#"本次任务场景是「AI 出看板」：围绕用户需求设计一组指标卡与图表。先用工具理解数据，再做统计汇总，最后调用 save_artifact 将看板配置落盘（前端会渲染该产物）。最终答案中说明看板包含哪些指标与图表、数据依据是什么。"#;

/// 场景差异化段落：报表
const REPORT_PROMPT: &str = r#"本次任务场景是「AI 出报表」：围绕用户需求产出一份结构化分析报告（背景、数据口径、关键统计结论、图表建议）。先用工具理解数据并计算关键统计量，最后调用 save_artifact 将报告落盘（前端会渲染该产物）。最终答案中给出报告摘要。"#;

/// 场景系统提示词：底座 + 场景段落 + 数据目录摘要拼接（循环零分支——scene 只决定拼接哪段）
pub fn system_prompt(scene: Scene, manifest_summary: Option<&str>) -> String {
    let section = match scene {
        Scene::Ask => ASK_PROMPT,
        Scene::Dashboard => DASHBOARD_PROMPT,
        Scene::Report => REPORT_PROMPT,
    };
    match manifest_summary {
        Some(summary) => format!("{BASE_PROMPT}\n\n{section}\n\n{summary}"),
        None => format!("{BASE_PROMPT}\n\n{section}"),
    }
}

/// 项目数据目录摘要：由 manifest 裁剪生成（与 list_datasources 同一事实源），
/// 供系统提示词注入——AI 直接带着表目录开答。无登记表 → None（不注入空段落）。
pub fn manifest_summary(manifest: &Manifest) -> Option<String> {
    if manifest.tables.is_empty() {
        return None;
    }
    let mut lines = vec!["当前项目数据目录（namespace.table，行数为登记值）：".to_string()];
    let compact = manifest.tables.len() > MANIFEST_SUMMARY_MAX_TABLES;
    for table in &manifest.tables {
        if compact {
            lines.push(format!(
                "- {}.{}（{} 行）",
                namespace_name(table.namespace),
                table.name,
                table.row_count
            ));
        } else {
            let columns: Vec<String> = table
                .columns
                .iter()
                .map(|c| format!("{}({})", c.name, column_type_name(c.ty)))
                .collect();
            lines.push(format!(
                "- {}.{}（{} 行，列: {}）",
                namespace_name(table.namespace),
                table.name,
                table.row_count,
                columns.join(", ")
            ));
        }
    }
    if !manifest.connections.is_empty() {
        let conns: Vec<String> = manifest
            .connections
            .iter()
            .map(|c| format!("{}.{}@{}:{}/{}", c.kind, c.user, c.host, c.port, c.database))
            .collect();
        lines.push(format!("已注册外部连接（本期仅登记不连接）：{}", conns.join("；")));
    }
    lines.push(format!(
        "以上表均为只读（origin 导入表物理不可写），查询经 sql_query 的 READ_ONLY 通道执行，单次返回上限 {READ_QUERY_MAX_ROWS} 行。"
    ));
    Some(lines.join("\n"))
}

/// namespace 展示名
fn namespace_name(namespace: crate::data::TableNamespace) -> &'static str {
    match namespace {
        crate::data::TableNamespace::Origin => "origin",
        crate::data::TableNamespace::Derived => "derived",
        crate::data::TableNamespace::Metrics => "metrics",
    }
}

/// ColumnType 展示名（与 analysis 镜像口径一致）
fn column_type_name(ty: crate::data::ColumnType) -> &'static str {
    match ty {
        crate::data::ColumnType::Text => "text",
        crate::data::ColumnType::Integer => "integer",
        crate::data::ColumnType::Float => "float",
        crate::data::ColumnType::Boolean => "boolean",
        crate::data::ColumnType::DateTime => "datetime",
        crate::data::ColumnType::Unknown => "unknown",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{ColumnSchema, OriginRef, TableEntry, TableNamespace};

    /// 三场景提示词共享底座且包含各自差异化段落
    #[test]
    fn test_system_prompt_covers_base_and_scene_section() {
        for scene in [Scene::Ask, Scene::Dashboard, Scene::Report] {
            let prompt = system_prompt(scene, None);
            assert!(prompt.contains("描述性统计"), "底座应包含领域定位");
            assert!(prompt.contains("workspace"), "底座应包含 workspace 约定");
        }
        assert!(system_prompt(Scene::Ask, None).contains("AI 问数"));
        assert!(system_prompt(Scene::Dashboard, None).contains("AI 出看板"));
        assert!(system_prompt(Scene::Report, None).contains("AI 出报表"));
    }

    /// manifest 摘要注入：含表列清单与只读说明；空 manifest → None
    #[test]
    fn test_manifest_summary_injected_when_present() {
        let prompt = system_prompt(Scene::Ask, Some("- origin.sales（2 行，列: amount(float)）"));
        assert!(prompt.contains("origin.sales"), "摘要应出现在提示词中");
        assert!(prompt.contains("AI 问数"));

        let empty = Manifest::default();
        assert!(manifest_summary(&empty).is_none(), "无表不注入");
    }

    /// manifest 摘要裁剪：超过上限仅列名 + 行数，不含列明细
    #[test]
    fn test_manifest_summary_compact_over_limit() {
        let tables = (0..MANIFEST_SUMMARY_MAX_TABLES + 1)
            .map(|i| TableEntry {
                name: format!("t{i}"),
                namespace: TableNamespace::Origin,
                columns: vec![ColumnSchema { name: "a".into(), ty: crate::data::ColumnType::Float }],
                row_count: i as u64,
                origin: OriginRef::Derived { from: vec![] },
                imported_at: chrono::Utc::now(),
            })
            .collect();
        let manifest = Manifest {
            schema_version: 1,
            tables,
            datasources: vec![],
            connections: vec![],
            scripts: vec![],
        };
        let summary = manifest_summary(&manifest).expect("有表必有摘要");
        assert!(summary.contains("t0"), "表名保留");
        assert!(!summary.contains("a(float)"), "超限不列列明细");
    }
}

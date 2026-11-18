// analysis 模块：描述性统计分析引擎
// 职责：对 data 模块产出的统一中间表示做描述性统计计算
// 约束：只依赖 shared；禁止直接访问数据源（须经 data 模块）

pub mod chart;
pub mod describe;

pub use chart::{
    default_chart_limit, gen_chart_config, Agg, ChartSpec, ChartType, Measure, DEFAULT_CHART_LIMIT,
    MAX_CHART_LIMIT,
};
pub use describe::{
    describe, CategoricalStats, ColumnDesc, ColumnStats, NumericStats, StatKind, TopValue,
    TOP_VALUES_LIMIT,
};

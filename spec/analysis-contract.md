# spec/analysis-contract.md — analysis 统计分析行为契约

> 源码映射：`src-tauri/src/analysis/`（见 pipeline.config.yaml `spec_mapping`）
> 本模块行为变更时，须同步更新本文件（/facai-contract）。

## 行为契约清单

| 标识符 | 描述 |
|-------|------|
| （待实现后登记） | 描述性统计分析引擎，输入来自 data 模块的统一中间表示 |
| `analysis.describe.modes` | 数值列输出六数概括+均值标准差；分类列输出 unique+top10（含 boolean/datetime）；空值计入 missing |
| `analysis.chart.config` | 图表配置 = group by 维度列 + 度量聚合，输出含已聚合 data 数组与 encodings；聚合字段名固定 `<列名>_<agg>`；超 limit 按第一个度量降序截断（不合并 other） |

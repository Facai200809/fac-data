# spec/agent-contract.md — agent 智能体核心行为契约

> 源码映射：`src-tauri/src/agent/`（见 pipeline.config.yaml `spec_mapping`）
> 本模块行为变更时，须同步更新本文件（/facai-contract）。

## 行为契约清单

| 标识符 | 描述 |
|-------|------|
| （待实现后登记） | ReAct + Loop 主循环：思考 → 行动 → 观察，直到产出最终答案或达到迭代上限 |
| `tool.registry.scene-assembly` | 工具注册表按场景装配 builtin 子集：Ask=数据接入组+分析组；Dashboard/Report=追加产物组；ack 组不注册（沙箱未启用） |
| `tool.registry.name-clash` | 工具名全局唯一；重名时后注册者（外部来源）覆盖 builtin 并记 warn 日志 |
| `tool.registry.unknown-name` | 执行未知工具名返回 `AppError::InvalidArgs`（供循环层回传模型自纠） |
| `tool.ack.skeleton` | ack 组 4 工具（read_file/write_file/run_js/run_python）desc 完整但执行统一返回未启用错误，且不进入任何场景装配 |

# 决策存档总纲

本目录记录 fac-data 项目的方向级决策（ADR 模式）。**只记"为什么这么做"，不记"怎么实现"**——实现细节归 `docs/plans/`。

> 样式参数、颜色数值等非方向性细节不入档；涉及整体风格方向变化的才登记于此。

## 索引

| 编号 | 标题 | 状态 | 日期 | 一句话描述 |
|------|------|------|------|-----------|
| 001 | 端侧产品定位 | Accepted | 2026-11-13 | 本地优先、离线可用，不做云依赖 |
| 002 | 数据存储双轨策略 | Accepted | 2026-11-13 | ORM+SQLite 只管自有数据，用户分析数据直连 |
| 003 | 双栈技术架构 | Accepted | 2026-11-13 | Tauri2+React19 前端，Rust 七模块分层后端 |
| 004 | 整体视觉方案 | Accepted | 2026-11-13 | 透明窗口+玻璃卡片+流光，双面主题 |
| 005 | 引入 Zustand 状态管理 | Accepted | 2026-11-13 | Zustand 收口全局状态，一期仅 system.theme |
| 006 | 会话数据模型与 workspace | Accepted | 2026-11-18 | 三层模型归应用级单库，workspace 只放数据与产物 |
| 007 | 统一工具体系 | Accepted | 2026-11-18 | 单一 Tool trait，builtin 基础包与 MCP 适配同构 |
| 008 | 智能体执行架构 | Accepted | 2026-11-18 | 单一 ReAct 主循环 + genai 模型接入 + 事件流推送 |
| 009 | 上下文自动压缩 | Accepted | 2026-11-18 | 每轮估算 token 超 400k 触发 LLM 总结压缩，检查点落库 |
| 010 | 模型配置与逐次选择 | Accepted | 2026-11-19 | 两表一对多配置，prompt bar 逐次带 model_id 查表解析 |
| 011 | .fac 数据基建与 DuckDB 单一事实源 | Accepted | 2026-11-24 | .fac 目录契约 + DuckDB 库 + 三 schema 写权限 + manifest 目录页 |

## 决策状态说明

- `Accepted`：当前生效
- `Superseded by NNN`：已被后续决策取代，正文保留供追溯
- `Deprecated`：已废弃

## 历史决策前身

- `docs/origin-idea/init.md` —— 项目最初的设想记录（产品雏形与技术诉求）

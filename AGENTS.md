# fac-data

端侧（桌面端）面向描述性统计数据分析垂直领域的智能体应用。Tauri 框架，Rust 后端（智能体、数据接入、分析引擎、持久化）+ React/shadcn-ui/TypeScript 前端。核心能力：AI 问数、AI 出看板、AI 出报表与报告，支持用户自定义 MCP 与 Skill 扩展。

## 目录结构

```
fac-data/
├── ARCHITECTURE.md            ← 架构全景（7 个 Rust 模块 + 依赖方向 + 分层约定）
├── src-tauri/src/             ← Rust 后端
│   ├── app/                   ← Tauri 入口 + IPC command 层（前后端唯一桥接点）
│   ├── agent/                 ← ReAct + Loop 智能体核心
│   ├── data/                  ← 数据接入（Excel/CSV/JSON/外部库直连，无 ORM）
│   ├── analysis/              ← 描述性统计分析引擎
│   ├── store/                 ← ORM + SQLite（仅自有数据：用户配置、习惯）
│   ├── ext/                   ← MCP / 用户自定义 Skill 加载与管理
│   └── shared/                ← 共享类型与工具（叶子模块）
├── src/                       ← 前端（pages / components / hooks / lib / stores / types）
│   └── lib/                   ← Tauri IPC 调用唯一归口层
├── spec/                      ← 行为契约（agent/data/analysis/store/ext 五模块映射）
├── docs/
│   ├── design/                ← 设计文档
│   ├── plans/                 ← 实现计划
│   └── origin-idea/           ← 原始想法
├── decisions/                 ← 决策存档（ADR）
└── .agents/
    ├── pipeline.config.yaml   ← 流水线配置（selfcheck 与各 skill 的唯一配置入口）
    ├── rules/                 ← 编码规则 / 测试规范 / 领域红线
    └── skills/                ← 工作流技能（facai-* 与 ui-sdk 等）
```

## 必读规则

- `.agents/rules/coding-rule.md`（always_on）：编写或修改任何代码前必读——依赖方向红线、import 规范、错误处理、DTO、配置三同步
- `.agents/rules/test-rule.md`（编写测试时）：测试归口与拆分规范
- `.agents/rules/domain-extra-rule.md`（always_on）：5 条领域红线——数据接入归口 data / store 不碰分析数据 / IPC 归口 lib 层 / 密钥不落源码 / 禁硬编码 SQL（智能体运行时动态生成除外）

## 工作流技能

| 命令 | 用途 |
|------|------|
| `/facai-decision` | 决策建档（ADR，归档到 `decisions/`） |
| `/facai-plan` | 依据 `docs/design/` 生成 `docs/plans/` 分步骤实现计划 |
| `/facai-coding` | 依据计划落地为代码，完成后自动自检 |
| `/facai-selfcheck` | 代码自检（依赖红线 + 编译 + 测试 + 契约同步，config 驱动） |
| `/facai-contract` | 行为契约冲突检查与更新（`spec/`） |
| `/facai-review` | 独立语义审核计划与代码 |

## ui-sdk

Before using ui-sdk:
- Follow the ui-sdk skill if it's installed.
- Read `node_modules/@ui-sdk/react/docs/llms.txt`.

To build a new component:
- Also search `node_modules/@ui-sdk/react/docs/core.md` by heading.
- Read `rendering.md` next to it (`node_modules/@ui-sdk/react/docs/rendering.md`).

Project conventions for ui-sdk:
- This project's styled component layer is shadcn + Tailwind (based on `@base-ui/react`). ui-sdk is the headless behavior layer only: keep shadcn components as-is, and use ui-sdk for components shadcn lacks or when replacing an interaction's behavior while keeping its shadcn markup/styles.
- Never mix behavior sources within one component: a single component must use either Base UI/Radix behaviors or ui-sdk behaviors, not both. Nesting two behavior layers causes double handling of keyboard/focus events.
- ui-sdk has no portals/providers. Popups and overlays must manage their own mounting (e.g. render conditionally or use a portal element you create).

## 关键命令

```bash
cargo check --manifest-path src-tauri/Cargo.toml   # 构建检查
cargo test --manifest-path src-tauri/Cargo.toml --lib   # Rust 测试
npm run build / npm test                            # 前端构建 / 测试（vitest）
python .agents/skills/facai-selfcheck/scripts/selfcheck.py   # 提交前自检
```

## 硬约束速记

- 依赖只能往下走：`app` → `agent` → 底层模块 → `shared`；`data`/`analysis`/`store`/`ext` 同层禁互依
- 用户分析数据只走 `data`，`store` 只存自有数据（ORM + SQLite）
- 前端只有 `lib/` 能调 Tauri IPC
- 公开 API 必须有中文文档注释

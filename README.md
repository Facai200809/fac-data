# fac-data — 桌面端 AI 问数智能体

端侧（桌面端）面向**描述性统计数据分析**垂直领域的智能体应用：接入 Excel / CSV / JSON / 各类数据库，通过内置的极简 **ReAct + Loop 智能体**实现 AI 问数、AI 出看板、AI 出报表与报告，支持用户自定义扩展 MCP 与 Skill。

> 定位一句话：**Rust 原生自研 Agent 运行时 + DuckDB 数据管道**，落地为开箱即用的桌面 AI 数据分析应用。智能体内核不依赖 LangChain 等框架，从零实现循环、工具协议与扩展机制。

---

## 核心特性

- **自研 ReAct + Loop 智能体** — Rust 原生实现（`react_loop` / `loop_guard` / `provider` / `registry` / `sandbox` / `tools`），含事件流、取消控制、上下文自动压缩（ADR-009）与模型选择机制（ADR-010）
- **事件驱动 UI** — AgentEvent 事件流（`loopStarted` / `tokenDelta` / `reasoningDelta` / `toolCallStarted` / `toolCallFinished` …）经 Tauri event 推送前端，逐步渲染推理与工具执行过程
- **DuckDB 单一事实源** — 数据源以 `.fac/manifest.json` 注册制管理（ADR-011），Excel / CSV / JSON / 外部数据库直连导入，内存查询被 SQL 取代
- **统一工具系统** — 模块级注册表注入 Warehouse（ADR-007），MCP 适配器接入远程工具，JS / Python 沙箱执行扩展代码
- **安全边界** — 数据源路径防穿越（canonicalize + symlink 检查）、加密凭证注册表（shared/crypto）、密钥不落源码、禁硬编码 SQL
- **严格分层架构** — 七模块单向依赖白名单，同层互依与反向依赖均为红线，自动化自检守住边界

## 技术栈

| 领域 | 技术 |
|------|------|
| 桌面框架 | Tauri |
| Agent 后端 | Rust 原生（自研 ReAct + Loop） |
| 前端 | React + shadcn-ui + TypeScript + Tailwind |
| 状态管理 | Zustand |
| 自有数据 | ORM + SQLite（仅用户配置与习惯） |
| 分析数据 | DuckDB（单一事实源，直连不走 ORM） |
| 扩展 | MCP + 用户自定义 Skill（JS / Python 沙箱） |
| 测试 | Rust 集成测试 + vitest（前端） |

## 架构总览

```
        ┌──────────── 前端（TypeScript）────────────┐
        │  pages / components / hooks / stores      │
        │        │                                  │
        │        ▼                                  │
        │       lib  ──(Tauri IPC)──▶  app          │
        └───────────────────────────────┼───────────┘
                                        │
        ┌──────────── Rust 后端 ────────▼───────────┐
        │                   app                     │
        │        ┌──────┬─┴────┬────────┐           │
        │        ▼      ▼      ▼        ▼           │
        │      agent   data  analysis  store   ext  │
        │     (─┬──────┴──┬───┴────┬───┴┬───)        │
        │       ▼         ▼        ▼    ▼            │
        │                 shared                    │
        └────────────────────────────────────────────┘
```

依赖只能往下走（往叶子方向），禁止反向：

```
app      → agent, data, analysis, store, ext, shared
agent    → data, analysis, store, ext, shared
data / analysis / store / ext 互依（红线，协作必须经 agent 或 app 调度）
shared   → （叶子模块，零依赖）
前端 components / pages → 直接 invoke（红线，IPC 归口 lib 层）
```

## 快速开始

### 前置依赖

- Rust 1.85+
- Node.js（前端构建）
- Tauri CLI 及系统依赖（见 [Tauri 官方文档](https://tauri.app/start/prerequisites/)）

### 常用命令

```bash
# 后端
cargo check                    # 编译检查
cargo test                     # Rust 集成测试（agent_loop_guard / sandbox / warehouse 等）

# 前端
npm run build                  # 构建
npm test                       # vitest 测试

# 工程自检
python .agents/skills/facai-selfcheck/scripts/selfcheck.py
```

## 文件布局

```
fac-data/
├── src-tauri/
│   └── src/
│       ├── app/                    Tauri 入口 + IPC command 层（前后端唯一桥接点）
│       ├── agent/                  ReAct + Loop 智能体核心
│       ├── data/                   数据接入（Excel/CSV/JSON/DB 直连 + manifest 注册制）
│       ├── analysis/               描述性统计分析引擎
│       ├── store/                  ORM + SQLite（自有数据，不碰分析数据）
│       ├── ext/                    MCP / 用户自定义 Skill 加载与管理
│       └── shared/                 共享类型与工具（叶子模块）
├── src/                            前端（React + TS）
│   ├── pages/  components/  hooks/
│   ├── lib/                        IPC 调用唯一归口层
│   ├── stores/                     Zustand 状态管理
│   └── types/                      IPC DTO 的前端类型镜像
├── spec/                           行为契约（agent / analysis / data / ext / store）
├── decisions/                      决策存档（ADR 001–011）
└── docs/plans/                     分步实现计划（5 组，每组 8–10 步）
```

## 工程治理

- **行为契约**：`spec/` 下五份契约文档约定模块对外行为（如 `data.resolve.path-safety`、`loop.event-protocol`、`loop.cancel`、`tool.data.warehouse-injection`）
- **ADR 决策存档**：11 篇（000–011），关键决策均有记录可溯（上下文压缩 / 模型选择 / 工具统一注册表 / DuckDB 单一事实源等）
- **AI 辅助开发流水线**：`.agents/` 下自建 skill 体系（decision / plan / coding / selfcheck / contract / review），契约与自检脚本驱动开发

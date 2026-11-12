# fac-data 架构

> 本文件由 `/facai-init` 根据用户描述的模块和依赖关系生成。
> 架构变更时，手动更新本文件并同步 `pipeline.config.yaml` 的 `architecture` 段。

## 目标

端侧（桌面端）面向描述性统计数据分析这一垂直领域的智能体应用：接入 Excel/CSV/JSON/各类数据库数据，通过内置的极简 ReAct + Loop 智能体实现 AI 问数、AI 出看板、AI 出报表与报告，支持用户自定义扩展 MCP 与 Skill。

## 技术栈

- **框架**：Tauri（端侧 GUI）
- **后端**：Rust 原生（智能体、数据接入、分析引擎、持久化）
- **前端**：React + shadcn-ui + TypeScript
- **自有数据存储**：ORM + SQLite（仅存用户配置、用户习惯等项目自有数据）
- **用户分析数据**：直连接入（Excel/CSV/JSON/外部数据库），**不走 ORM**

## 模块清单

### Rust 后端（`src-tauri/src/`）

| 模块 | 职责 |
|------|------|
| `app` | Tauri 入口 + IPC command 层，前后端唯一桥接点 |
| `agent` | ReAct + Loop 智能体核心，AI 问数/出看板/出报表的调度中枢 |
| `data` | 数据接入层：Excel/CSV/JSON 解析、外部数据库直连（用户分析数据，无 ORM） |
| `analysis` | 描述性统计分析引擎 |
| `store` | 自有数据持久化：ORM + SQLite（用户配置、习惯），**不碰用户分析数据** |
| `ext` | MCP 与用户自定义 Skill 的加载与管理 |
| `shared` | 共享类型、错误定义、工具函数（叶子模块，无依赖） |

### 前端（`src/`）

| 模块 | 职责 |
|------|------|
| `pages` | 页面级组件 |
| `components` | 通用 UI 组件（基于 shadcn-ui） |
| `hooks` | React hooks |
| `lib` | **IPC 调用唯一归口层**：封装 Tauri invoke |
| `stores` | 前端状态管理 |
| `types` | IPC DTO 的前端类型镜像 |

## 依赖方向

> 核心原则：依赖只能往下走，禁止反向。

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

合法依赖方向（白名单）：

```
app      → agent, data, analysis, store, ext, shared
agent    → data, analysis, store, ext, shared
data     → shared
analysis → shared
store    → shared
ext      → shared
shared   → （无依赖，叶子模块）

前端: pages/components/hooks/stores → lib
前端: lib → Tauri IPC（仅 lib 层允许调用 invoke）
```

禁止的反向依赖（红线）：

```
shared   → 任何模块（反向，红线）
data/analysis/store 互依（同层互依，红线；协作必须经 agent 或 app 调度）
analysis → agent / app（下层反向依赖上层，红线）
前端 components/pages → 直接 invoke（绕过 lib 层，红线）
```

## 分层约定

- **共享层（shared）**：纯叶子模块，只被依赖、不依赖任何模块；存放跨模块类型、错误定义与工具函数。
- **应用层模块间依赖规则**：`data` / `analysis` / `store` / `ext` 之间**禁止互相依赖**，协作必须经 `agent`（业务调度）或 `app`（IPC 转发）完成。
- **前后端边界**：前端只感知 `lib` 层封装的 IPC 接口，不感知 Rust 内部模块结构；Rust 侧 `app` 是唯一 IPC 入口。

## 文件布局

```
fac-data/
├── src-tauri/
│   └── src/
│       ├── main.rs / lib.rs        ← Tauri 入口（app 模块）
│       ├── app/                    ← IPC command 层
│       ├── agent/                  ← ReAct + Loop 智能体
│       ├── data/                   ← 数据接入（Excel/CSV/JSON/DB 直连）
│       ├── analysis/               ← 描述性统计分析引擎
│       ├── store/                  ← ORM + SQLite（自有数据）
│       ├── ext/                    ← MCP / 用户自定义 Skill
│       └── shared/                 ← 共享类型与工具（叶子）
├── src/                            ← 前端（React + TS）
│   ├── pages/
│   ├── components/
│   ├── hooks/
│   ├── lib/                        ← IPC 调用唯一归口
│   ├── stores/
│   └── types/
├── spec/                           ← 行为契约
├── docs/
│   ├── design/                     ← 设计文档
│   ├── plans/                      ← 实现计划
│   └── origin-idea/                ← 原始想法
└── decisions/                      ← 决策存档（ADR）
```

## 源码根目录

- Rust 后端：`src-tauri/src/`
- 前端：`src/`

---
trigger: always_on
---

# fac-data 编码规则

> 本规则始终生效。编写或修改任何代码前，必须遵守以下全部指令。
> 架构背景详见 `ARCHITECTURE.md`；本文件是落地到代码层的可执行约束。
>
> ⚠️ 本文件由 `/facai-init` 根据本项目双语言栈（Rust 后端 + TypeScript 前端）和架构生成。
> 修改本文件后，同步更新 `.agents/pipeline.config.yaml` 中对应的检测项。

---

## 1. 依赖方向（红线）

**Rust 后端（`src-tauri/src/`）**，按架构白名单执行：

| 模块 | 允许依赖 | 禁止依赖（红线） |
|------|---------|----------------|
| `app` | agent, data, analysis, store, ext, shared | — |
| `agent` | data, analysis, store, ext, shared | app |
| `data` | shared | agent, analysis, store, ext, app |
| `analysis` | shared | agent, data, store, ext, app |
| `store` | shared | agent, data, analysis, ext, app |
| `ext` | shared | agent, data, analysis, store, app |
| `shared` | —（叶子模块） | **任何模块** |

- 典型红线示例：`shared/` 内出现 `use crate::agent`、`use crate::data` 等，一律违规。
- **同层禁互依**：`data` / `analysis` / `store` / `ext` 之间不得 `use` 彼此；协作必须经 `agent`（业务调度）或 `app`（IPC 转发）。

**前端（`src/`）**：

- `pages` / `components` / `hooks` / `stores` 只能依赖 `lib`（以及 `components`/`hooks`/`stores` 间的合理复用）。
- **只有 `lib/` 允许调用 Tauri IPC（`invoke` / `@tauri-apps/api`）**，其余目录出现即为红线。
- 前端不得感知 Rust 内部模块结构，只依赖 `lib` 暴露的函数签名与 `types/` 中的类型。

## 2. import 与模块可见性

**Rust**：

- 模块间引用统一用 `use crate::<module>::...` 绝对路径；禁止 `super::super::` 这类多级相对路径。
- 每个模块目录的对外可见面通过 `mod.rs`（或模块根文件）中的 `pub mod` / `pub use` 声明；非 `pub` 项视为模块私有，其他模块不得绕道引用。
- 跨模块只引用对方 `pub use` 再导出的类型/函数，不深入对方内部子模块路径（如禁止 `use crate::data::reader::internal::...`）。

**TypeScript**：

- 统一使用 `@/` 路径别名（指向 `src/`），禁止 `../../..` 三级及以上相对路径。
- 模块对外 API 通过 `index.ts` `export` 声明；其他文件不深入模块内部文件路径。

## 3. 错误处理与日志

**Rust**：

- 错误一律用 `?` 向上传播；错误类型用 `thiserror` 定义，跨模块边界在 `shared` 中定义公共错误枚举。
- **禁止** `unwrap()` / `expect()` / `panic!()` / `unreachable!()` 出现在业务代码（测试代码 `#[cfg(test)]` 内允许）。
- **禁止** `let _ =` 吞掉 `Result` 返回值；必须处理或显式 `let _ = ... ` 仅限确实无需处理的副作用调用并附注释。
- 日志统一用 `tracing`（`info!` / `warn!` / `error!`）；业务代码**禁止** `println!` / `dbg!` / `eprintln!`。
- 日志与错误信息不得包含 API key、密码、用户数据内容等敏感信息。

**TypeScript**：

- 错误用 `throw new Error(...)` 或 Result 风格返回值向上传播；**禁止**空 `catch` 块吞错。
- **禁止** `as any` 与双重断言 `as unknown as`。
- IPC 调用的失败必须在 `lib` 层包装为带语义的错误对象，不让原始错误裸抛到 UI 层。

## 4. 数据结构 / DTO

- **自有数据与用户分析数据严格分离**：`store` 的 ORM 实体只映射项目自有数据（用户配置、习惯），实体类型不出 `store` 模块边界——对外暴露独立的 DTO。
- 用户分析数据（Excel/CSV/JSON/外部库）在 `data` 模块内解析为统一的中间表示，不引入 ORM。
- IPC command 的入参/出参结构定义在 `shared`（Rust）并 `serde` 序列化；前端在 `src/types/` 维护对应的 TS 类型，字段名保持一致（camelCase 序列化由 serde `rename_all` 统一处理）。
- **禁止在源码任何位置硬编码 SQL 语句**（字符串字面量中出现 SELECT/INSERT/UPDATE/DELETE 等）；ORM 查询用查询构建器。例外：智能体**运行时动态生成**的 SQL 不受此限（详见 `domain-extra-rule.md`）。
- **应用级主库的表主键 ID 一律用 UUID**（字符串形式，`uuid::Uuid::new_v4()` 生成）；migration 机制自身的版本表为独立机制，不在此限制。禁止用自增整数做应用数据表主键。

## 5. 配置

- 应用配置（LLM endpoint、API key 等）经 `store`（SQLite）持久化管理，**API key 等敏感信息禁止硬编码在源码、前端可见处或提交到仓库**。
- 配置遵循**三处同步**原则：配置文件（或默认值定义）+ 示例文件 + 加载代码，三处的字段必须一致；新增配置项时三处同步更新。
- 配置加载时必须做校验（缺字段、非法值要有明确错误），不允许静默回退到未声明的默认值。

## 6. 注释与命名

- 命名：Rust —— 类型 `PascalCase`、函数/变量 `snake_case`、常量 `UPPER_SNAKE`；TS —— 组件/类型 `PascalCase`、函数/变量 `camelCase`、常量 `UPPER_SNAKE`。
- 公开 API 和复杂逻辑必须有中文文档注释：Rust 用 `///`，TS 用 JSDoc。
- 注释解释「为什么」，不复述「代码做了什么」。

## 7. 复用与代码组织

- **能复用的绝不重新造轮子**：优先复用项目已有代码和标准库，避免重复实现已存在的功能。
- **复杂功能先调研社区方案**：引入新依赖前，先确认生态是否已有成熟、维护活跃的库，实在没有才考虑自己实现。
- **决定自己造轮子必须有充足理由**：在 commit / PR 说明中给出明确依据，不得仅凭「不想引依赖」就自行实现。
- **严禁脚本堆叠式的屎山代码**：大段可复用的逻辑必须抽成函数或模块；同一段代码不得在多处复制粘贴。
- **函数与文件长度控制**：不建议超长 `fn` 和超长单文件；但若业务确有必要允许保留——同样反对为了拆分而拆分。

## 8. 提交前自检

改动后运行自检确认无违规：

```bash
python .agents/skills/facai-selfcheck/scripts/selfcheck.py
```

快速模式（跳过编译，仅静态检查）：

```bash
python .agents/skills/facai-selfcheck/scripts/selfcheck.py --fast
```

## 9. 领域红线（摘要）

以下红线的完整定义与检测方式见 `domain-extra-rule.md`：

1. 用户分析数据接入统一走 `data` 模块入口
2. `store` 不碰用户分析数据
3. 前端 IPC 调用归口 `lib` 层
4. 密钥/敏感信息不落源码
5. 禁止硬编码 SQL（运行时动态生成除外）

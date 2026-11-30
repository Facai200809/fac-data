---
trigger: always_on
---

# fac-data 领域专用规则

> 本文件记录**特定业务领域的架构红线**——那些通用编码规则（`coding-rule.md`）无法覆盖的领域约束。
>
> 与 `coding-rule.md` 的区别：
> - `coding-rule.md`：与语言/架构相关的通用编码规范（向导推导生成）
> - `domain-extra-rule.md`：特定业务领域的架构红线（用户补充）
>
> 本文件由 `/facai-init` 引导用户声明（第 3b 步），后续可随时补充。
> 其中可静态检测的条目会同步到 `pipeline.config.yaml` 的 `domain_checks` 段。

## 规则清单

### 1. 数据接入统一走 data 模块（红线）

**规则描述**：用户分析数据（Excel / CSV / JSON / 外部数据库）只能经 `data` 模块的统一入口接入。`agent`、`analysis`、`ext`、`app` 中禁止直接建立数据源连接或直接读取数据文件。

**理由**：保证数据源的连接管理、格式解析、错误处理、权限控制有唯一收口，避免各模块散落接入逻辑导致行为不一致与资源泄漏。

**检测方式**：静态检测——非 `data` 模块的 Rust 源码中出现数据连接/解析器初始化（如 `Connection::open`、`Pool::connect`、`calamine::`、`csv::ReaderBuilder` 等）即违规。同步至 config `domain_checks`。

### 2. store 不碰用户分析数据（红线）

**规则描述**：`store` 模块（ORM + SQLite）只持久化项目自有数据（用户配置、用户习惯）。用户要分析的业务数据**禁止**写入 SQLite/ORM，也禁止在 `store` 中引入文件解析器或外部数据库驱动。

**理由**：端侧应用的自有数据量小、结构稳定，与分析数据（可能很大、schema 不可控）的生命周期完全不同；混存会导致 SQLite 膨胀、备份混乱与安全边界模糊。

**检测方式**：静态检测——`store/` 目录出现 `calamine`、`csv::` 等数据解析/外部驱动引用即违规（WARN 级，可能存在误报）。同步至 config `domain_checks`。

### 3. 前端 IPC 调用归口 lib 层（红线）

**规则描述**：前端只有 `src/lib/` 允许调用 Tauri IPC（`invoke` / `@tauri-apps/api`）。`pages`、`components`、`hooks`、`stores` 一律通过 `lib` 封装的函数调用后端。

**理由**：IPC 接口是前后端唯一契约面，归口管理便于统一错误包装、类型同步、mock 测试与接口变更追踪。

**检测方式**：静态检测——`src/components`、`src/pages`、`src/hooks`、`src/stores` 中出现 `invoke(` 或 `@tauri-apps/api` 导入即违规。同步至 config `domain_checks`。

### 4. 密钥不落源码（红线）

**规则描述**：LLM API key、数据库密码等敏感信息只能经 `store`（SQLite）或系统凭据管理持久化，**禁止**硬编码在 Rust/TS 源码、前端可见字符串或提交到仓库。

**理由**：端侧应用源码可能被逆向、被开源；密钥硬编码是直接的安全漏洞。

**检测方式**：静态检测——源码中出现 `api_key` / `apiKey` / `secret` / `password` 类字段的字符串字面量赋值即违规（WARN 级）。同步至 config `domain_checks`。

### 5. 禁止硬编码 SQL（红线，含运行时例外）

**规则描述**：禁止在**源码任何位置**硬编码 SQL 语句（字符串字面量中出现 `SELECT ... FROM` / `INSERT INTO` / `UPDATE ... SET` / `DELETE FROM`）。自有数据查询一律走 ORM 查询构建器。

**例外（用户明确声明）**：**智能体在运行时动态生成的 SQL 不受此限**——后续若给智能体添加 SQL 执行工具，由 LLM/智能体在运行时拼接或生成的 SQL 不被视为违规；本条红线约束的是写死在源码里的静态 SQL 字符串。

**例外二（ADR-011 声明）**：data 模块导入管道由 manifest 元数据**运行时拼装**的 COPY/建表/查询语句不受此限——与 agent 运行时生成 SQL 同一豁免精神：语句形态由注册元数据驱动，非开发者硬编码；业务 SQL 仍禁止出现在源码。

**理由**：硬编码 SQL 绕过 ORM 的类型安全与注入防护；而智能体运行时 SQL 是产品能力本身（用户问数），其输入来自用户查询而非开发者硬编码，属于受控的运行时行为。

**检测方式**：静态检测——源码字符串字面量中出现 SQL 关键字模式即违规（WARN 级，运行时生成逻辑不匹配字符串字面量模式，天然不冲突）。同步至 config `domain_checks`。

### 6. 表结构变更只走 migration（红线）

**规则描述**：`store` 模块 ORM 选型 SeaORM，一切建表与表结构变更（CREATE / ALTER / DROP 等 DDL）**只能通过 migration 迁移文件**（`store/migration/`）提交，随应用启动执行迁移。源码任何位置禁止手写 SQL DDL 字符串执行（字符串字面量中出现 `CREATE TABLE` / `ALTER TABLE` / `DROP TABLE` 等）。

**理由**：migration 是表结构的唯一事实来源，保证端侧升级路径可重复、可回溯；散落的手写 DDL 会造成 schema 漂移，端侧 SQLite 没有 DBA 兜底，必须靠迁移机制约束。

**检测方式**：静态检测——除 `src-tauri/src/store/migration/` 外，Rust 源码中出现 DDL 关键字模式即违规（FAIL）。同步至 config `domain_checks`。

---

## 补充指引

- 新增领域红线时，在本文件追加章节
- 若新红线可静态检测（grep 能覆盖），同步在 `pipeline.config.yaml` 的 `domain_checks` 段追加检测项
- 若新红线涉及行为契约变更，同步调用 `/facai-contract` 更新 `spec/`

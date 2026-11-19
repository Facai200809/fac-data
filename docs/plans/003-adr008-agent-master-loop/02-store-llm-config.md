# 步骤 02：store LLM 配置表（m0002 + 实体 + config 服务）

> 文件：`src-tauri/src/store/migration/m0002_llm_config.rs`、`src-tauri/src/store/migration/mod.rs`、`src-tauri/src/store/entities/llm_config.rs`、`src-tauri/src/store/entities/mod.rs`、`src-tauri/src/store/service/config.rs`、`src-tauri/src/store/service/mod.rs`
> 依赖：[步骤 01](./01-shared-agent-types.md)（LlmConfigDto / SaveLlmConfigInput）

---

## 目标

新增 `llm_config` 单行配置表（migration m0002）与实体，提供配置读取（无行返回默认）与 upsert 保存服务，为 provider（步骤 05）与设置页（步骤 09）供数。

---

## 模块结构

```
src-tauri/src/store/
├── migration/
│   ├── mod.rs              ← 扩展：Migrator Vec 追加 Box::new(m0002::Migration)
│   └── m0002_llm_config.rs ← [新] 建表迁移（sea-orm-migration TableCreateStatement）
├── entities/
│   ├── mod.rs              ← 扩展：pub mod llm_config;
│   └── llm_config.rs       ← [新] 实体（与既有 message.rs 同风格手写）
└── service/
    ├── mod.rs              ← 扩展：pub mod config; + DEFAULT_CONTEXT_WINDOW 常量
    └── config.rs           ← [新] get / save
```

---

## 核心定义

### 表结构（m0002，DDL 只走 migration，红线 §6）

```
llm_config:
  id              integer PK          ← 恒为 1（单行配置）
  model           text NOT NULL       ← genai resolver 形式 "provider:model"
  base_url        text NULL           ← 自定义端点
  api_key         text NULL           ← 密钥（仅经本表持久化，禁日志）
  context_window  bigint NOT NULL     ← 上下文窗口 token 数
  temperature     real NULL           ← 采样温度
  updated_at      timestamp NOT NULL
```

### store/service/config.rs

```rust
/// 读取有效配置：无行时返回默认值（不落库，首次 save 才建行）。
/// 默认值：model = DEFAULT_MODEL（复用既有常量 "deepseek:deepseek-chat"），
/// base_url / api_key / temperature = None，context_window = DEFAULT_CONTEXT_WINDOW
pub async fn get(db: &DatabaseConnection) -> Result<LlmConfigDto, AppError>;

/// 保存配置（upsert 单行 id=1）：trim 校验后写入，返回保存后的完整配置。
/// 校验（违规 → AppError::InvalidArgs）：model 非空；context_window > 0
/// （None 时取 DEFAULT_CONTEXT_WINDOW）；temperature ∈ [0.0, 2.0]（None 保留模型默认）
pub async fn save(db: &DatabaseConnection, input: SaveLlmConfigInput) -> Result<LlmConfigDto, AppError>;
```

### store/service/mod.rs 扩展

```rust
pub mod config;

/// 上下文窗口默认值（未配置时的兜底；ADR-009 压缩阈值判定的输入）
pub const DEFAULT_CONTEXT_WINDOW: u32 = 128_000;
```

---

## 调用关系

```
app::agent::llm_config_get ──▶ service::config::get ──▶ entities::llm_config（find_by_id(1)）
app::agent::llm_config_save ─▶ service::config::save ──▶ 实体 upsert（save 或 insert）
agent::provider（步骤 05） ──▶ service::config::get     ← 循环启动时读取有效配置
```

---

## 设计要点

1. **无行返回默认而非 migration 插默认行**：配置读取是高频路径、保存是低频路径；migration 保持纯 DDL（建表），默认值逻辑收敛在 service 一处（`get`），避免"表里有一行悄悄改"的隐性状态。配置校验按 coding-rule §5 不允许静默回退——`get` 的默认值是显式声明的出厂配置（DEFAULT_MODEL / DEFAULT_CONTEXT_WINDOW），非法值只会在 `save` 入口被拒。
2. **复用 DEFAULT_MODEL**：conversation.model 的默认值常量已存在（`"deepseek:deepseek-chat"`），配置表默认 model 直接复用，避免两处默认值漂移。
3. **api_key 明文入 SQLite 的取舍**：端侧单用户场景，coding-rule §5 与领域红线 §4 允许"经 store 持久化"；系统凭据管理（keychain）是后续增强，本期不做、字段形状不变（Option<String>），升级不改表。
4. **context_window 现在就存**：字段是 ADR-009 压缩阈值的输入，且设置页一期就展示；现在入库避免 m0003 改表。本期 agent 链路不消费（压缩未实现）。
5. **save 返回保存后的 DTO**：前端设置页保存后直接以返回值刷新表单与"已保存"态，不二次 get。

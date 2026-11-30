# 步骤 02：store conf_kv 表与密钥盐

> 文件：`src-tauri/src/store/migration/m0006_conf_kv.rs`、`src-tauri/src/store/entities/conf_kv.rs`、`src-tauri/src/store/service/conf_kv.rs`、`src-tauri/src/store/migration/mod.rs`、`src-tauri/src/store/entities/mod.rs`、`src-tauri/src/store/service/mod.rs`
> 依赖：无（并行起点；加密能力复用步骤 01 的 `shared::crypto::generate_salt`）

---

## 目标

新增通用 KV 表存单行零散配置项，migration seed 生成"密钥盐"，供凭证加密体系使用。

---

## 模块结构

```
src-tauri/src/store/
├── migration/
│   ├── mod.rs                ← 注册 m0006
│   └── m0006_conf_kv.rs      ← 新增：建表 + seed 盐
├── entities/
│   ├── mod.rs                ← 注册 conf_kv
│   └── conf_kv.rs            ← 新增
└── service/
    ├── mod.rs                ← 注册 conf_kv
    └── conf_kv.rs            ← 新增
```

---

## 核心定义

```rust
// entities/conf_kv.rs：通用 KV（key 主键，字符串）。存零散单值配置（密钥盐等），
// 不承载结构化业务数据——结构化配置仍走独立表（conf_provider / conf_model 先例）。
#[derive(DeriveEntityModel)]
#[sea_orm(table_name = "conf_kv")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub key: String,        // 配置项键
    pub value: String,      // 配置项值（字符串形态，结构化由调用方解析）
    pub updated_at: DateTime,
}

// service/conf_kv.rs
/// 盐的配置项键（常量，杜绝双写漂移）
pub const CREDENTIAL_SALT_KEY: &str = "credential_salt";

/// 读 KV：不存在返回 None（不静默兜底默认值，校验由调用方决定）
pub async fn get(db: &DatabaseConnection, key: &str) -> Result<Option<String>, AppError>;

/// 写 KV（upsert：ON CONFLICT 更新 value 与 updated_at）
pub async fn set(db: &DatabaseConnection, key: &str, value: &str) -> Result<(), AppError>;

/// 读盐，无则生成并落库（幂等）：get(CREDENTIAL_SALT_KEY) → None 时
/// 调 shared::crypto::generate_salt() 后 set。
/// 注意：并发首启竞争由主键冲突兜底（重读即可），盐一旦生成永不轮换内容。
pub async fn get_or_create_salt(db: &DatabaseConnection) -> Result<String, AppError>;
```

migration m0006：建 `conf_kv` 表（key TEXT PK / value TEXT / updated_at TIMESTAMP）+ seed 行（`credential_salt` = `shared::crypto::generate_salt()`，migration 执行时生成）。

---

## 调用关系

```
app/datasource.rs (步骤08) ──▶ service::conf_kv::get_or_create_salt(db)
                                              │（盐）
                                              ▼
                          data/connections.rs 注册表初始化（步骤06）
```

---

## 设计要点

1. **KV 表而非再建专表**：盐、将来其他单值开关（如 telemetry 开关）都是"单行零散配置"，一张 KV 表收敛，避免每项一张表的碎片化。
2. **seed 在 migration 中生成**：盐的生命周期与库同寿；migration 幂等（已存在则跳过 seed）。
3. **不遵循 UUID 主键约定**：KV 表主键语义是"键名"而非实体 ID，属配置机制表，与 conf_provider 等业务表区分。
4. 盐内容永不轮换落库覆盖——轮换走显式重加密流程（本期不实现，ADR 留档）。

---

## 验收

内联单测：get/set upsert 幂等；get_or_create_salt 二次调用返回同值；migration 跑通且 seed 行存在。

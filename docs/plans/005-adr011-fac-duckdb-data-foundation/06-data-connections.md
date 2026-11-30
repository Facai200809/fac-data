# 步骤 06：data/connections.rs —— 加密凭证注册表

> 文件：`src-tauri/src/data/connections.rs`、`src-tauri/src/data/mod.rs`
> 依赖：[步骤 01](./01-shared-crypto.md)（加密模块）、[步骤 03](./03-data-fac.md)（FacLayout）

---

## 目标

外部数据库连接注册表：非敏感参数明文、密码经 shared 加密落盘 `.fac/origin/connections.json`，启动解密入内存字典。本期仅注册管理，不接外部库导入（defer）。

---

## 模块结构

```
src-tauri/src/data/
├── connections.rs  ← 新增（本步骤核心）
└── mod.rs          ← pub use 更新
```

---

## 核心定义

```rust
// data/connections.rs：外部连接凭证注册表（ADR-011 §6）。
// 依赖方向说明：盐由 app 层从 store 读出后作参数传入（data 禁依赖 store）；
// 加解密直接调 shared::crypto（data → shared 合法）。

pub const CONNECTIONS_FILE: &str = "connections.json";

/// 连接登记项（非敏感参数明文 + 敏感字段密文）
#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionRecord {
    pub id: String,               // UUID（manifest ConnectionEntry.id 与之对应）
    pub kind: String,             // postgres | mysql | sqlite
    pub host: String,
    pub port: u16,
    pub database: String,
    pub user: String,
    /// 密码/凭证密文（base64(nonce‖ct)）；sqlite 类无凭证为 None
    pub encrypted_secret: Option<String>,
}

/// 解密后的内存形态（不出 data 模块边界，外部库导入时内部取用）
pub struct ConnectionSecret {
    pub record: ConnectionRecord,
    pub secret: Option<String>,   // 明文，仅内存持有
}

pub struct ConnectionRegistry { /* RwLock<HashMap<String, ConnectionSecret>> */ }

impl ConnectionRegistry {
    /// 初始化：读 connections.json → shared::crypto::derive_key(salt) + decrypt 逐条解密入缓存。
    /// 解密失败（盐不匹配/密文损坏）→ 该条目置为损坏态并 tracing::warn，不整体失败
    pub fn load(layout: &FacLayout, salt: &str) -> Result<ConnectionRegistry, AppError>;

    /// 新增：密码现场加密落盘 + 入缓存；同时向 manifest 登记 ConnectionEntry
    pub async fn add(&self, layout: &FacLayout, manifest: &mut Manifest,
                     input: NewConnection) -> Result<ConnectionRecord, AppError>;

    /// 删除：文件移除 + 缓存移除 + manifest 同步移除
    pub async fn remove(&self, layout: &FacLayout, manifest: &mut Manifest,
                        id: &str) -> Result<(), AppError>;

    /// 列表（脱敏：仅非敏感字段，供前端展示）
    pub fn list(&self) -> Vec<ConnectionSummary>;

    /// 取明文凭证（仅 data 模块内部/将来外部库导入路径可及，pub(crate)）
    pub(crate) fn resolve(&self, id: &str) -> Option<ConnectionSecret>;
}
```

---

## 调用关系

```
app（项目打开流程，步骤08）──▶ store::conf_kv::get_or_create_salt ──▶ ConnectionRegistry::load(layout, salt)
app/datasource.rs IPC ──▶ add / remove / list
                          └──▶ manifest 同步（ConnectionEntry）
```

---

## 设计要点

1. **盐过参数不过依赖**：data 拿到的是盐字符串，不 import store——同层互依红线不破，编排成本仅一条 app 层语句。
2. **单条损坏不拖垮整体**：某条密文解密失败只标记该条损坏（前端显示"凭证损坏需重新录入"），其余条目正常——盐轮换或文件手工编辑造成的局部损坏不放大。
3. **非敏感参数明文**：host/port/user 明文存 connections.json（该文件可进 git 的前提是密文足够，参数本身不敏感且 manifest 也要展示）。
4. **manifest 与 connections.json 职责切分**：manifest 只登记"有哪些连接"（给 AI 看），凭证本体在 connections.json（加密），id 关联。
5. 密码明文日志禁止：注册表全链路 tracing 输出不得含 secret（coding-rule §3 红线）。

---

## 验收

内联单测：add → load roundtrip（明文一致）；remove 后 load 不含该条；盐错误时该条置损坏态且其余正常；list 无 secret 泄露；connections.json 中不出现明文密码（字符串断言）。

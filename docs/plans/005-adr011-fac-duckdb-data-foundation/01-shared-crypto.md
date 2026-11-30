# 步骤 01：shared 通用加密模块

> 文件：`src-tauri/src/shared/crypto.rs`、`src-tauri/src/shared/mod.rs`
> 依赖：无（并行起点）

---

## 目标

提供"盐派生密钥 → AES-256-GCM 认证加密 → base64 密文"的通用加密能力，供凭证落盘（步骤 06）与盐生成（步骤 02）使用。

---

## 模块结构

```
src-tauri/src/shared/
├── mod.rs          ← 追加 pub mod crypto;
└── crypto.rs       ← 新增
```

新增 Cargo 依赖（均为 RustCrypto 生态）：`aes-gcm`、`hkdf`、`sha2`、`base64`、`rand`（rand 已有则复用）。

---

## 核心定义

```rust
// shared/crypto.rs：通用对称加密模块（叶子，仅依赖 RustCrypto crates）。
// 威胁边界（ADR-011 §6）：防 ".fac 目录被单独拷走/分享/进 git 时凭证泄露"，
// 不防整机磁盘被获取（盐在应用侧 store）。OS Keychain 为将来演进项。

/// HKDF-SHA256 从密钥盐派生 32 字节密钥；info 固定为 b"fac-data-credential-v1"（版本隔离）
pub fn derive_key(salt: &str) -> Result<[u8; 32], AppError>;

/// AES-256-GCM 加密：随机 12 字节 nonce，输出 base64(nonce ‖ ciphertext)
pub fn encrypt(key: &[u8; 32], plaintext: &str) -> Result<String, AppError>;

/// 解密 base64(nonce ‖ ciphertext)；认证失败（被篡改）→ AppError::DataFormat
pub fn decrypt(key: &[u8; 32], ciphertext_b64: &str) -> Result<String, AppError>;

/// 生成随机 32 位盐（字母 + 数字，加密安全随机），migration seed 与盐轮换共用
pub fn generate_salt() -> String;
```

---

## 调用关系

```
store/service/conf_kv (步骤02) ──▶ crypto::generate_salt      （seed 盐生成）
data/connections.rs  (步骤06) ──▶ crypto::derive_key/encrypt/decrypt
app/datasource.rs    (步骤08) ──▶ store 读盐 ──▶ data 注册表初始化（盐作参数传入）
```

---

## 设计要点

1. **盐不直接当密钥**：必须经 HKDF 派生，派生时带版本 info，将来算法升级可换 info 平滑迁移。
2. **认证加密选 GCM**：凭证被篡改时解密显式失败，不是静默还原错误数据。
3. **放 shared 而非 data**：store（盐生成）与 data（凭证加解密）两个模块都要用，shared 是唯一合法汇聚点（叶子模块，无反向依赖）。
4. 密文格式自包含 nonce，无需额外存储 nonce 状态。

---

## 验收

内联单测：roundtrip（encrypt→decrypt 还原）、篡改密文解密失败、盐长度/随机性（两次生成不同）、非法 base64 报错。

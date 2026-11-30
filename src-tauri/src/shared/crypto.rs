// shared/crypto.rs：通用对称加密模块（叶子，仅依赖 RustCrypto 加密生态与 rand 随机数库）。
// 职责：提供"盐派生密钥 → AES-256-GCM 认证加密 → base64 密文"与盐生成能力，
//       供 data 凭证落盘（connections.json，ADR-011 §6）与 store 盐 seed 共用——
//       store 与 data 同层禁互依，shared 是两者唯一的合法汇聚点。
// 威胁边界（ADR-011 §6）：防 ".fac 目录被单独拷走/分享/进 git 时凭证泄露"
//       （盐在应用侧 store）；不防整机磁盘被获取，属混淆级保护。OS Keychain 为将来演进项。

use aes_gcm::aead::generic_array::GenericArray;
use aes_gcm::aead::{Aead, AeadCore, KeyInit, OsRng};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use hkdf::Hkdf;
use rand::distributions::Alphanumeric;
use rand::Rng;
use sha2::Sha256;

use crate::shared::error::AppError;

/// HKDF 派生的 info 版本标识：派生时带版本 info，算法升级可换 info 平滑迁移
const KEY_INFO: &[u8] = b"fac-data-credential-v1";

/// 盐长度（字母 + 数字字符数）
const SALT_LEN: usize = 32;

/// AES-GCM nonce 字节数（GCM 标准 96 bit）
const NONCE_LEN: usize = 12;

/// HKDF-SHA256 从密钥盐派生 32 字节密钥：盐不直接当密钥，经 extract+expand 派生。
/// 同一盐确定性派生同一密钥；info 固定为 `fac-data-credential-v1`（版本隔离）。
pub fn derive_key(salt: &str) -> Result<[u8; 32], AppError> {
    if salt.is_empty() {
        return Err(AppError::InvalidArgs("密钥盐不能为空".into()));
    }
    // 盐作为 IKM 输入（提取段），info 携带用途版本（扩展段）
    let hk = Hkdf::<Sha256>::new(None, salt.as_bytes());
    let mut key = [0u8; 32];
    hk.expand(KEY_INFO, &mut key)
        .map_err(|e| AppError::Internal(format!("密钥派生失败: {e}")))?;
    Ok(key)
}

/// AES-256-GCM 加密：随机 12 字节 nonce，输出 `base64(nonce ‖ ciphertext)`。
/// 密文格式自包含 nonce，无需额外存储 nonce 状态。
pub fn encrypt(key: &[u8; 32], plaintext: &str) -> Result<String, AppError> {
    let cipher = Aes256Gcm::new(GenericArray::from_slice(key));
    let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
    let ct = cipher
        .encrypt(&nonce, plaintext.as_bytes())
        .map_err(|e| AppError::Internal(format!("加密失败: {e}")))?;
    let mut packed = Vec::with_capacity(NONCE_LEN + ct.len());
    packed.extend_from_slice(nonce.as_slice());
    packed.extend_from_slice(&ct);
    Ok(B64.encode(packed))
}

/// 解密 `base64(nonce ‖ ciphertext)`；认证失败（密文被篡改或密钥不匹配）→ `AppError::DataFormat`，
/// 不是静默还原错误数据（认证加密选 GCM 的理由，ADR-011 §6）。
pub fn decrypt(key: &[u8; 32], ciphertext_b64: &str) -> Result<String, AppError> {
    let packed = B64
        .decode(ciphertext_b64)
        .map_err(|e| AppError::DataFormat(format!("密文不是合法 base64: {e}")))?;
    if packed.len() <= NONCE_LEN {
        return Err(AppError::DataFormat("密文长度不足（缺少 nonce 或密文体）".into()));
    }
    let (nonce, ct) = packed.split_at(NONCE_LEN);
    let cipher = Aes256Gcm::new(GenericArray::from_slice(key));
    let pt = cipher
        .decrypt(Nonce::from_slice(nonce), ct)
        .map_err(|_| AppError::DataFormat("解密失败：密文被篡改或密钥不匹配".into()))?;
    String::from_utf8(pt).map_err(|_| AppError::DataFormat("解密结果不是合法 UTF-8".into()))
}

/// 生成随机 32 字符盐（字母 + 数字，加密安全随机），migration seed 与盐轮换共用。
/// thread_rng 为 ChaCha12 CSPRNG（操作系统熵播种），满足凭证场景的随机性要求。
pub fn generate_salt() -> String {
    rand::thread_rng()
        .sample_iter(&Alphanumeric)
        .take(SALT_LEN)
        .map(char::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// roundtrip：derive_key → encrypt → decrypt 完整还原（含中文与多字节字符）
    #[test]
    fn test_encrypt_decrypt_roundtrip() {
        let salt = generate_salt();
        let key = derive_key(&salt).expect("派生密钥");
        let plaintext = "pg 密码 P@ssw0rd 中文🎉";
        let ct = encrypt(&key, plaintext).expect("加密");
        assert_ne!(ct, plaintext, "密文不同于明文");
        assert_eq!(decrypt(&key, &ct).expect("解密"), plaintext);
    }

    /// 同盐确定性派生同一密钥；异盐派生不同密钥
    #[test]
    fn test_derive_key_deterministic_and_salt_sensitive() {
        let salt = generate_salt();
        let k1 = derive_key(&salt).expect("派生 k1");
        let k2 = derive_key(&salt).expect("派生 k2");
        assert_eq!(k1, k2);
        let other = derive_key(&generate_salt()).expect("派生 k3");
        assert_ne!(k1, other);
    }

    /// 空盐派生报 InvalidArgs
    #[test]
    fn test_derive_key_rejects_empty_salt() {
        assert!(matches!(derive_key(""), Err(AppError::InvalidArgs(_))));
    }

    /// 篡改密文（替换密文体字符）解密失败 → DataFormat，不静默还原
    #[test]
    fn test_decrypt_rejects_tampered_ciphertext() {
        let key = derive_key(&generate_salt()).expect("派生密钥");
        let ct = encrypt(&key, "secret").expect("加密");
        let mut tampered = ct.clone();
        let last = tampered.pop().expect("非空密文");
        // 翻转末字符（同为合法 base64 字符集），认证标签校验必须失败
        let flipped = if last == 'A' { 'B' } else { 'A' };
        tampered.push(flipped);
        let err = decrypt(&key, &tampered).expect_err("篡改必须失败");
        assert!(matches!(err, AppError::DataFormat(_)), "got: {err:?}");
    }

    /// 非法 base64 / 长度不足密文 → DataFormat
    #[test]
    fn test_decrypt_rejects_malformed_ciphertext() {
        let key = derive_key(&generate_salt()).expect("派生密钥");
        assert!(matches!(
            decrypt(&key, "!!不是base64!!"),
            Err(AppError::DataFormat(_))
        ));
        // 合法 base64 但内容短于 nonce 长度
        let short = B64.encode(b"tiny");
        assert!(matches!(
            decrypt(&key, &short),
            Err(AppError::DataFormat(_))
        ));
    }

    /// 盐：长度 32、仅字母数字、两次生成不同（随机性）
    #[test]
    fn test_generate_salt_length_and_randomness() {
        let s1 = generate_salt();
        let s2 = generate_salt();
        assert_eq!(s1.len(), 32);
        assert!(s1.chars().all(|c| c.is_ascii_alphanumeric()));
        assert_ne!(s1, s2);
    }
}

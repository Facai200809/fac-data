// data/connections.rs：外部连接凭证注册表（ADR-011 §6）。
// 职责：连接登记（非敏感参数明文 + 密码 AES-256-GCM 密文）落盘 .fac/origin/connections.json，
//       启动解密入内存字典；manifest 只登记"有哪些连接"（ConnectionEntry，给 AI 看），
//       凭证本体在本文件（加密），id 关联。
// 依赖方向说明：盐由 app 层从 store 读出后作参数传入（data 禁依赖 store）；
// 加解密直接调 shared::crypto（data → shared 合法）。全链路日志禁止输出明文 secret。
// 本期仅注册管理，不接外部库导入（defer）；resolve 供将来外部库导入路径取用。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

use crate::data::fac::{write_manifest, ConnectionEntry, FacLayout, Manifest};
use crate::shared::crypto;
use crate::shared::error::AppError;

/// connections.json 文件名（位于 .fac/origin/）
pub const CONNECTIONS_FILE: &str = "connections.json";

/// connections.json 内容形态（条目数组）
#[derive(Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ConnectionFile {
    entries: Vec<ConnectionRecord>,
}

/// 连接登记项（非敏感参数明文 + 敏感字段密文）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionRecord {
    /// UUID（manifest ConnectionEntry.id 与之对应）
    pub id: String,
    /// postgres | mysql | sqlite（本期仅注册不连接）
    pub kind: String,
    pub host: String,
    pub port: u16,
    pub database: String,
    pub user: String,
    /// 密码/凭证密文（base64(nonce‖ct)）；sqlite 类无凭证为 None
    pub encrypted_secret: Option<String>,
}

/// 解密后的内存形态（不出 data 模块边界，外部库导入时内部取用）
#[derive(Debug, Clone)]
pub struct ConnectionSecret {
    pub record: ConnectionRecord,
    /// 明文凭证，仅内存持有；sqlite 类无凭证为 None
    pub secret: Option<String>,
}

/// 前端展示形态（脱敏：仅非敏感字段 + 凭证状态）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionSummary {
    pub id: String,
    pub kind: String,
    pub host: String,
    pub port: u16,
    pub database: String,
    pub user: String,
    /// 凭证状态：ok（密文可解密）/ broken（盐不匹配或密文损坏，需重新录入）
    pub secret_state: String,
}

/// 新建连接入参（密码明文只经内存，不落日志）
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewConnection {
    pub kind: String,
    pub host: String,
    pub port: u16,
    pub database: String,
    pub user: String,
    /// 密码/凭证；sqlite 类无凭证可缺省
    pub secret: Option<String>,
}

/// 单条注册表的内存态：记录 + 缓存明文（解密失败 → 损坏态，secret 为 None 且标记 broken）
#[derive(Debug, Clone)]
struct RegistryEntry {
    record: ConnectionRecord,
    /// 解密结果：Ok(明文) / Err(损坏态)
    secret_state: Result<Option<String>, ()>,
}

impl RegistryEntry {
    /// 是否损坏态（解密失败）
    fn broken(&self) -> bool {
        self.secret_state.is_err()
    }
}

/// 连接注册表：connections.json 落盘 + 内存解密缓存。
/// 密钥在 load 时由盐派生后驻内存（与已解密凭证同级的信任边界），add 时现场加密。
#[derive(Debug, Clone)]
pub struct ConnectionRegistry {
    entries: Arc<RwLock<HashMap<String, RegistryEntry>>>,
    key: Arc<[u8; 32]>,
}

/// connections.json 路径（.fac/origin/ 下）
fn file_path(layout: &FacLayout) -> PathBuf {
    layout.origin_dir.join(CONNECTIONS_FILE)
}

/// 读 connections.json；文件不存在 → 空文件形态（容错首启）
fn read_file(layout: &FacLayout) -> Result<ConnectionFile, AppError> {
    let path = file_path(layout);
    if !path.is_file() {
        return Ok(ConnectionFile::default());
    }
    let raw = std::fs::read_to_string(&path)?;
    serde_json::from_str(&raw).map_err(|e| AppError::DataFormat(format!("connections.json 解析失败: {e}")))
}

/// 原子写 connections.json（tmp → rename，与 manifest 同一口径）
fn write_file(layout: &FacLayout, file: &ConnectionFile) -> Result<(), AppError> {
    let path = file_path(layout);
    let raw = serde_json::to_string_pretty(file)
        .map_err(|e| AppError::Internal(format!("connections.json 序列化失败: {e}")))?;
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, raw)?;
    if let Err(e) = std::fs::rename(&tmp, &path) {
        // rename 失败清理 tmp 避免残留半成品（清理失败无碍，主错误上抛）
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

impl ConnectionRegistry {
    /// 初始化：读 connections.json → shared::crypto::derive_key(salt) + decrypt 逐条解密入缓存。
    /// 解密失败（盐不匹配/密文损坏）→ 该条目置为损坏态并 tracing::warn，不整体失败
    /// （单条损坏不拖垮整体：盐轮换或手工编辑造成的局部损坏不放大）。
    pub fn load(layout: &FacLayout, salt: &str) -> Result<ConnectionRegistry, AppError> {
        let key = crypto::derive_key(salt)?;
        let file = read_file(layout)?;
        let mut entries = HashMap::new();
        for record in file.entries {
            let secret_state = match &record.encrypted_secret {
                None => Ok(None),
                Some(ct) => match crypto::decrypt(&key, ct) {
                    Ok(plain) => Ok(Some(plain)),
                    Err(e) => {
                        tracing::warn!(connection_id = %record.id, "连接凭证解密失败，条目置为损坏态: {e}");
                        Err(())
                    }
                },
            };
            entries.insert(
                record.id.clone(),
                RegistryEntry { record, secret_state },
            );
        }
        Ok(ConnectionRegistry {
            entries: Arc::new(RwLock::new(entries)),
            key: Arc::new(key),
        })
    }

    /// 新增：密码现场加密落盘 + 入缓存；同时向 manifest 登记 ConnectionEntry
    pub async fn add(
        &self,
        layout: &FacLayout,
        manifest: &mut Manifest,
        input: NewConnection,
    ) -> Result<ConnectionSummary, AppError> {
        let encrypted_secret = match &input.secret {
            Some(plain) => Some(crypto::encrypt(&self.key, plain)?),
            None => None,
        };
        let record = ConnectionRecord {
            id: uuid::Uuid::new_v4().to_string(),
            kind: input.kind,
            host: input.host,
            port: input.port,
            database: input.database,
            user: input.user,
            encrypted_secret,
        };
        let secret_state = Ok(input.secret);
        let summary = Self::summary_of(&record, false);

        // 落盘（read-modify-write 由调用方串行保证；文件写与缓存更新一起完成）
        let mut file = read_file(layout)?;
        file.entries.push(record.clone());
        write_file(layout, &file)?;
        manifest.connections.push(ConnectionEntry {
            id: record.id.clone(),
            kind: record.kind.clone(),
            host: record.host.clone(),
            port: record.port,
            database: record.database.clone(),
            user: record.user.clone(),
        });
        write_manifest(layout, manifest)?;
        self.entries.write().await.insert(record.id.clone(), RegistryEntry { record, secret_state });
        Ok(summary)
    }

    /// 删除：文件移除 + 缓存移除 + manifest 同步移除
    pub async fn remove(
        &self,
        layout: &FacLayout,
        manifest: &mut Manifest,
        id: &str,
    ) -> Result<(), AppError> {
        let mut file = read_file(layout)?;
        let before = file.entries.len();
        file.entries.retain(|r| r.id != id);
        if file.entries.len() == before {
            return Err(AppError::NotFound(format!("连接不存在: {id}")));
        }
        write_file(layout, &file)?;
        manifest.connections.retain(|c| c.id != id);
        write_manifest(layout, manifest)?;
        self.entries.write().await.remove(id);
        Ok(())
    }

    /// 列表（脱敏：仅非敏感字段 + 凭证状态，供前端展示）
    pub async fn list(&self) -> Vec<ConnectionSummary> {
        self.entries
            .read()
            .await
            .values()
            .map(|e| Self::summary_of(&e.record, e.broken()))
            .collect()
    }

    /// 取明文凭证（仅 data 模块内部可及；外部库导入 defer 到后续步骤，先留通道）
    #[allow(dead_code)]
    pub(crate) async fn resolve(&self, id: &str) -> Option<ConnectionSecret> {
        let guard = self.entries.read().await;
        guard.get(id).map(|e| ConnectionSecret {
            record: e.record.clone(),
            secret: e.secret_state.clone().ok().flatten(),
        })
    }

    /// 前端展示形态构造（明文/密文不出场）
    fn summary_of(record: &ConnectionRecord, broken: bool) -> ConnectionSummary {
        ConnectionSummary {
            id: record.id.clone(),
            kind: record.kind.clone(),
            host: record.host.clone(),
            port: record.port,
            database: record.database.clone(),
            user: record.user.clone(),
            secret_state: if broken { "broken".into() } else { "ok".into() },
        }
    }
}

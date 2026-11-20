// shared/error.rs：应用统一公共错误。
// 职责：跨模块边界（store → app → 前端）只传递本类型；
//       对前端序列化为 { code, message }，供 lib 层包装语义化错误。

use serde::{Serialize, Serializer};

/// 应用统一公共错误。跨模块边界（store → app → 前端）只传递本类型。
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    /// 数据库读写失败（sea-orm DbErr 的归一化形态）
    #[error("数据库错误: {0}")]
    Db(String),
    /// 请求的资源（项目 / 会话 / 消息）不存在
    #[error("资源不存在: {0}")]
    NotFound(String),
    /// 项目 workspace 路径已被其他项目占用
    #[error("项目路径已存在: {0}")]
    DuplicatePath(String),
    /// 路径无效（不存在、非绝对路径、格式非法等）
    #[error("路径无效: {0}")]
    InvalidPath(String),
    /// 文件系统操作失败（目录创建等）
    #[error("文件系统错误: {0}")]
    Io(String),
    /// 工具入参不合法（schema 校验失败、未知参数、取值超界）
    #[error("参数不合法: {0}")]
    InvalidArgs(String),
    /// 数据文件解析失败（格式损坏、编码异常、超出大小上限）
    #[error("数据格式错误: {0}")]
    DataFormat(String),
    /// 扩展连接（MCP server 等）通信失败
    #[error("扩展连接错误: {0}")]
    Ext(String),
    /// 沙箱执行失败（超时、白名单拦截、路径越界、运行时异常等）
    #[error("沙箱错误: {0}")]
    Sandbox(String),
    /// 其余执行期失败（能力未启用等）
    #[error("内部错误: {0}")]
    Internal(String),
    /// 目标会话已有进行中的循环，拒绝并发执行（交互态错误，前端按 code 分支提示）
    #[error("智能体任务进行中: {0}")]
    AgentBusy(String),
}

impl AppError {
    /// 错误码：取变体名 snake_case，前端据此做分支提示（如 duplicate_path → "路径已存在"）
    fn code(&self) -> &'static str {
        match self {
            AppError::Db(_) => "db",
            AppError::NotFound(_) => "not_found",
            AppError::DuplicatePath(_) => "duplicate_path",
            AppError::InvalidPath(_) => "invalid_path",
            AppError::Io(_) => "io",
            AppError::InvalidArgs(_) => "invalid_args",
            AppError::DataFormat(_) => "data_format",
            AppError::Ext(_) => "ext",
            AppError::Sandbox(_) => "sandbox",
            AppError::Internal(_) => "internal",
            AppError::AgentBusy(_) => "agent_busy",
        }
    }
}

/// Tauri command 出参错误需 Serialize：序列化为 { code, message } 结构，
/// 前端 lib/chat.ts 据此包装带语义的错误对象，不让原始错误裸抛到 UI 层。
impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut s = serializer.serialize_struct("AppError", 2)?;
        s.serialize_field("code", self.code())?;
        s.serialize_field("message", &self.to_string())?;
        s.end()
    }
}

/// sea-orm::DbErr → AppError::Db 的 From 转换，service 层可用 `?` 直传。
impl From<sea_orm::DbErr> for AppError {
    fn from(e: sea_orm::DbErr) -> Self {
        AppError::Db(e.to_string())
    }
}

/// std::io::Error → AppError::Io 的 From 转换（目录创建等文件系统操作）。
impl From<std::io::Error> for AppError {
    fn from(e: std::io::Error) -> Self {
        AppError::Io(e.to_string())
    }
}

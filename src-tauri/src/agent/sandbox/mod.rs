// agent/sandbox/mod.rs：ack 组嵌入式沙箱运行时（ADR-007 修订版安全模型）。
// 职责：组装白名单策略 / uv 安装器 / JS 与 Python 运行时四个子模块；
//       限额常量集中在本文件顶部，便于统一调整。
// 安全模型（2026-11-19 用户决策）：网络全开放；仅禁进程执行与项目路径外文件访问
// （Python 侧经审计钩子行为级拦截，JS 侧结构性无此两类 API）。

pub mod installer;
pub mod js;
pub mod py;
pub mod whitelist;

/// JS 执行总超时（毫秒，含 fetch 等待）
pub const JS_TIMEOUT_MS: u64 = 10_000;
/// Python 执行超时（毫秒）；安装三方库另有独立超时（见 installer::INSTALL_TIMEOUT_MS）
pub const PY_TIMEOUT_MS: u64 = 30_000;
/// JS 沙箱内存上限（字节）
pub const JS_MEMORY_LIMIT: usize = 256 * 1024 * 1024;
/// 脚本输出（stdout / 返回值）文本上限（字节），超出截断并附标记
pub const OUTPUT_MAX_BYTES: usize = 64 * 1024;
/// fetch 响应体读取上限（字节），超出截断
pub const FETCH_BODY_MAX_BYTES: usize = 10 * 1024 * 1024;
/// read_file 单次读取大小上限（字节）——文件本体硬上限，超限直接拒绝
pub const FILE_READ_MAX_BYTES: u64 = 1024 * 1024;
/// read_file 输出字符上限——超出按行边界截断，并提示使用 offset/limit 范围读取
pub const FILE_READ_OUTPUT_MAX_CHARS: usize = 20_000;

/// 输出截断：超出上限时截断并附标记（stdout / console / 返回值共用）
pub fn truncate_output(text: String) -> String {
    if text.len() <= OUTPUT_MAX_BYTES {
        return text;
    }
    let mut cut = OUTPUT_MAX_BYTES;
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}…\n[输出超出 {} 字节上限，已截断]", &text[..cut], OUTPUT_MAX_BYTES)
}

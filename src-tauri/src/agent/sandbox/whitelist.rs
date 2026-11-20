// agent/sandbox/whitelist.rs：沙箱策略数据与纯函数（安全核心，独立单测）。
// 职责两部分：
//   1. 安装白名单——治理「允许自动安装什么包」（venv 即白名单的运行时投影，
//      白名单外第三方包在运行时天然 ImportError，无需 import 层拦截）；
//   2. 审计钩子策略——进程事件黑名单 + 文件事件路径收口判定（is_path_allowed），
//      由 py.rs 的审计钩子消费（网络不在限制范围：2026-11-19 用户决策）。
// 纯函数零 IO 依赖（canonicalize 除外），脱离解释器可测。

use std::path::{Component, Path};

use crate::shared::error::AppError;

/// 白名单内的三方库条目（版本锁定，行为可审计）
#[derive(Debug, Clone, Copy)]
pub struct PyPackage {
    /// pip 包名（安装用）
    pub name: &'static str,
    /// import 名（与 pip 包名可能不同，如 scikit-learn → sklearn）
    pub import_name: &'static str,
    /// 版本锁定约束（uv pip install 的 == 语义）
    pub version: &'static str,
}

/// 三方库安装白名单：首包为空占位（用户决策：按需增补、不预装、不捆绑 wheel）。
/// 增补只治理「允许自动安装的包」——运行时行为不受此表限制。
pub const PY_PACKAGE_WHITELIST: &[PyPackage] = &[];

/// 进程执行类审计事件黑名单（Python 侧禁 bash/进程的落点）。
/// 覆盖 PEP 578 进程类事件 + ctypes 动态装载（堵 ctypes 调 libc system() 的绕行面）；
/// os.chdir 为进程全局副作用（影响应用其他线程）且破坏相对路径解析基准，一并禁。
pub const PROCESS_BLOCK_EVENTS: &[&str] = &[
    "os.system",
    "os.exec",
    "os.fork",
    "os.forkpty",
    "os.spawn",
    "os.posix_spawn",
    "os.startfile",
    "subprocess.Popen",
    "pty.spawn",
    "ctypes.dlopen",
    "ctypes.dlsym",
    "ctypes.call_function",
    "os.chdir",
];

/// 文件访问类审计事件 → 事件参数中路径的下标集合。
/// `open_code`（import 加载器）**在收口范围**但命中库只读根放行——防脚本经
/// sys.path 注入加载任意外部 .py（等于读任意文件）；shutil 的 copyfile/move/rmtree
/// 经底层 os 事件（os.remove/os.rename）已被覆盖。
pub const FILE_AUDIT_EVENTS: &[(&str, &[usize])] = &[
    ("open", &[0]),
    ("open_code", &[0]),
    ("os.open", &[0]),
    ("os.remove", &[0]),
    ("os.unlink", &[0]),
    ("os.rename", &[0, 1]),
    ("os.replace", &[0, 1]),
    ("os.mkdir", &[0]),
    ("os.makedirs", &[0]),
    ("os.rmdir", &[0]),
    ("os.truncate", &[0]),
    ("os.link", &[0, 1]),
    ("os.symlink", &[0, 1]),
    ("os.listdir", &[0]),
    ("os.scandir", &[0]),
    ("os.readlink", &[0]),
    ("os.chmod", &[0]),
    ("os.chown", &[0]),
    ("shutil.copyfile", &[0, 1]),
];

/// 按事件名查文件事件的路径参数下标集合
pub fn file_event_paths(event: &str) -> Option<&'static [usize]> {
    FILE_AUDIT_EVENTS
        .iter()
        .find(|(name, _)| *name == event)
        .map(|(_, idx)| *idx)
}

/// 路径收口判定：路径（相对路径按 workspace 解析）是否落在 workspace 内。
/// 判定规则：
///   1. 绝对路径直接判定；相对路径 join 到 workspace 后判定；
///   2. 已存在的路径 canonicalize 解析软链后做前缀判定（软链逃逸同被拒）；
///   3. 尚不存在的路径（写入场景）：向上找最近存在祖先 canonicalize，
///      剩余尾部成分必须是普通段（拒绝 `..` 成分）后拼回判定。
///
/// workspace 自身 canonicalize 失败视为收口失败（fail-closed）。
pub fn is_path_allowed(path: &str, workspace: &Path) -> bool {
    match workspace.canonicalize() {
        Ok(ws) => is_path_allowed_canonical(path, &ws),
        Err(_) => false,
    }
}

/// 路径收口判定（canonical 基准版）：workspace 已 canonicalize 时免重复解析
/// （审计钩子热路径——每次文件事件都会调用）。判定规则同 [is_path_allowed]。
pub fn is_path_allowed_canonical(path: &str, canonical_ws: &Path) -> bool {
    let raw = Path::new(path);
    let abs = if raw.is_absolute() {
        raw.to_path_buf()
    } else {
        canonical_ws.join(raw)
    };
    // 已存在：软链解析后前缀判定
    if let Ok(real) = abs.canonicalize() {
        return real.starts_with(canonical_ws);
    }
    // 尚不存在：向上回溯最近存在祖先，尾部成分必须是普通段
    let mut existing = abs.clone();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let real = loop {
        match existing.canonicalize() {
            Ok(real) => break real,
            Err(_) => match existing.parent() {
                Some(parent) => {
                    match existing.file_name() {
                        // 尾部出现非普通成分（`..` / 根）→ 字面穿越，直接拒
                        Some(name) if matches!(
                            Path::new(&name).components().next(),
                            Some(Component::Normal(_))
                        ) => tail.push(name.to_os_string()),
                        _ => return false,
                    }
                    existing = parent.to_path_buf();
                }
                None => return false,
            },
        }
    };
    let target = tail
        .iter()
        .rev()
        .fold(real, |acc, name| acc.join(name));
    target.starts_with(canonical_ws)
}

/// 预扫描脚本源码中的顶层 import / from-import 语句，提取顶层模块名集合。
/// 仅做静态词法提取（不执行脚本），动态 import 由运行时天然报 ImportError 兜底。
/// 用途：命中安装白名单的缺失包提前安装；非白名单三方模块快速拒绝。
pub fn scan_py_imports(code: &str) -> Vec<String> {
    let mut modules = Vec::new();
    let mut in_paren_import = false; // from X import ( 多行括号态：括号内行不再解析 import
    for line in code.lines() {
        let line = line.trim();
        // 跳过注释行与空行；括号态内行只统计括号闭合
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if in_paren_import {
            if line.contains(')') {
                in_paren_import = false;
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("import ") {
            // import a.b.c as x, d → 提取 a、d（顶层模块段）
            for part in rest.split(',') {
                let part = part.trim();
                let name = part
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .split('.')
                    .next()
                    .unwrap_or("");
                push_unique(&mut modules, name);
            }
        } else if let Some(rest) = line.strip_prefix("from ") {
            // from a.b.c import (x, y) → 提取 a
            let module = rest
                .split_whitespace()
                .next()
                .unwrap_or("")
                .split('.')
                .next()
                .unwrap_or("");
            push_unique(&mut modules, module);
            if rest.contains('(') && !rest.contains(')') {
                in_paren_import = true;
            }
        }
    }
    modules
}

/// 去重追加（跳过空串与重复项）
fn push_unique(modules: &mut Vec<String>, name: &str) {
    if !name.is_empty() && !modules.iter().any(|m| m == name) {
        modules.push(name.to_string());
    }
}

/// 按模块名（import 名）查安装白名单条目
pub fn find_package(module: &str) -> Option<&'static PyPackage> {
    PY_PACKAGE_WHITELIST
        .iter()
        .find(|pkg| pkg.import_name == module)
}

/// 校验安装请求：包名必须命中白名单且版本取白名单锁定值，否则拒绝。
/// installer 在 spawn uv 前必须先过本函数——白名单外任何包不允许联网安装。
pub fn validate_install(name: &str, version: &str) -> Result<&'static PyPackage, AppError> {
    let pkg = PY_PACKAGE_WHITELIST
        .iter()
        .find(|p| p.name == name)
        .ok_or_else(|| {
            AppError::Sandbox(format!(
                "包 {name} 不在自动安装白名单内，禁止安装（白名单共 {} 个包）",
                PY_PACKAGE_WHITELIST.len()
            ))
        })?;
    if pkg.version != version {
        return Err(AppError::Sandbox(format!(
            "包 {name} 版本必须锁定为 {}（拒绝安装 {version}）",
            pkg.version
        )));
    }
    Ok(pkg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// is_path_allowed：workspace 内相对路径放行
    #[test]
    fn test_is_path_allowed_inside_workspace() {
        let ws = tempfile::tempdir().expect("tempdir");
        assert!(is_path_allowed("out.txt", ws.path()));
        assert!(is_path_allowed("sub/dir/a.csv", ws.path()));
    }

    /// is_path_allowed：workspace 外绝对路径拒绝
    #[test]
    fn test_is_path_allowed_outside_rejected() {
        let ws = tempfile::tempdir().expect("tempdir");
        assert!(!is_path_allowed("/etc/passwd", ws.path()));
        assert!(!is_path_allowed(
            "/Users/other/secret.txt",
            ws.path()
        ));
    }

    /// is_path_allowed：字面 `..` 穿越（已存在目标）拒绝
    #[test]
    fn test_is_path_allowed_traversal_rejected() {
        let ws = tempfile::tempdir().expect("tempdir");
        let outside = tempfile::tempdir().expect("tempdir");
        let outside_file = outside.path().join("victim.txt");
        fs::write(&outside_file, "x").expect("write");
        let outside_str = outside_file.to_string_lossy().to_string();
        // 绝对路径直接拒
        assert!(!is_path_allowed(&outside_str, ws.path()));
        // 相对 `..` 穿越到外部的已存在文件拒
        let depth = ws.path().components().count();
        let mut rel = String::new();
        for _ in 0..depth {
            rel.push_str("../");
        }
        rel.push_str(outside_file.to_string_lossy().trim_start_matches('/'));
        assert!(!is_path_allowed(&rel, ws.path()), "rel: {rel}");
    }

    /// is_path_allowed：软链指向 workspace 外拒绝（逃逸兜底）
    #[cfg(unix)]
    #[test]
    fn test_is_path_allowed_symlink_escape_rejected() {
        let ws = tempfile::tempdir().expect("tempdir");
        let outside = tempfile::tempdir().expect("tempdir");
        let outside_file = outside.path().join("secret.txt");
        fs::write(&outside_file, "x").expect("write");
        let link = ws.path().join("link.txt");
        std::os::unix::fs::symlink(&outside_file, &link).expect("symlink");
        assert!(!is_path_allowed("link.txt", ws.path()));
    }

    /// is_path_allowed：尚不存在的写入路径（含嵌套父目录）按普通段判定
    #[test]
    fn test_is_path_allowed_nonexistent_write_target() {
        let ws = tempfile::tempdir().expect("tempdir");
        // workspace 内新建嵌套文件放行
        assert!(is_path_allowed("sub/new/out.txt", ws.path()));
        // 相对 `..` 字面穿越（目标不存在）拒绝
        assert!(!is_path_allowed("../escape.txt", ws.path()));
    }

    /// is_path_allowed：workspace 本身不存在时 fail-closed
    #[test]
    fn test_is_path_allowed_fail_closed_on_bad_workspace() {
        assert!(!is_path_allowed(
            "a.txt",
            Path::new("/nonexistent-workspace-for-test-xyz")
        ));
    }

    /// scan_py_imports：import 与 from 两种形态、多模块、别名、嵌套模块
    #[test]
    fn test_scan_py_imports_basic() {
        let code = "\
import json
import os.path as osp, sys
from collections import OrderedDict
from a.b.c import d
import numpy as np
";
        assert_eq!(
            scan_py_imports(code),
            vec!["json", "os", "sys", "collections", "a", "numpy"]
        );
    }

    /// scan_py_imports：from X import ( 多行括号内的行不再解析为 import
    #[test]
    fn test_scan_py_imports_parenthesized_from() {
        let code = "\
from collections import (
    OrderedDict,
    defaultdict,
)
import math
x = import_fake  # 变量名含 import 不误判
";
        assert_eq!(scan_py_imports(code), vec!["collections", "math"]);
    }

    /// scan_py_imports：注释行跳过、重复模块去重
    #[test]
    fn test_scan_py_imports_comments_and_dedup() {
        let code = "\
# import fake_in_comment
import json
import json
";
        assert_eq!(scan_py_imports(code), vec!["json"]);
    }

    /// find_package / validate_install：首包空白名单的拒绝语义
    #[test]
    fn test_validate_install_rejects_non_whitelisted() {
        assert!(find_package("requests").is_none());
        let err = validate_install("requests", "2.0.0").expect_err("must reject");
        assert!(matches!(err, AppError::Sandbox(_)));
    }

    /// file_event_paths：open 单路径、rename 双路径、open_code 已纳入收口
    #[test]
    fn test_file_event_paths() {
        assert_eq!(file_event_paths("open"), Some(&[0][..]));
        assert_eq!(file_event_paths("os.rename"), Some(&[0, 1][..]));
        assert_eq!(file_event_paths("open_code"), Some(&[0][..]));
        assert_eq!(file_event_paths("socket.connect"), None);
    }
}

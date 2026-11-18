// tests/common/mod.rs：集成测试共享 fixture。
// 构造临时 workspace（样例 csv/json 文件），tempdir 守卫随作用域自动清理。

use std::path::{Path, PathBuf};

use tempfile::TempDir;

/// 测试 workspace：tempdir + 样例数据文件
pub struct TestWorkspace {
    _temp: TempDir,
    root: PathBuf,
}

impl TestWorkspace {
    /// workspace 根目录路径
    pub fn path(&self) -> &Path {
        &self.root
    }
}

/// 构造临时 workspace：
/// - `sales.csv`：含数值/文本/空值列（product/region/amount/quantity/note）
/// - `people.json`：顶层 array of objects（name/age/active）
pub fn test_workspace() -> TestWorkspace {
    let temp = TempDir::new().expect("tempdir");
    let root = temp.path().to_path_buf();
    std::fs::write(
        root.join("sales.csv"),
        "product,region,amount,quantity,note\n\
         A,华东,120.5,3,\n\
         B,华北,89.9,,缺货\n\
         A,华南,45,10,\n\
         C,华东,300,2,\n",
    )
    .expect("write sales.csv");
    std::fs::write(
        root.join("people.json"),
        r#"[{"name":"alice","age":30,"active":true},{"name":"bob","age":25,"active":false},{"name":"carol","age":30,"active":true}]"#,
    )
    .expect("write people.json");
    TestWorkspace { _temp: temp, root }
}

---
trigger: model_decision
description: 当需要编写测试代码时必看
---

# fac-data 测试代码规范

> 本规则始终生效。编写或修改任何测试代码前，必须遵守以下全部指令。
> 与 `coding-rule.md` 配套：后者约束业务代码，本文件约束测试代码。
>
> ⚠️ 本文件由 `/facai-init` 根据本项目双语言栈（Rust 后端 + TypeScript 前端）生成。

---

## 1. 测试必须归口（红线）

**禁止随地大小测。**

**Rust 后端（`src-tauri/`）**：

- 单元测试：跟随被测模块，写在模块文件内的 `#[cfg(test)] mod tests` 中（Rust 惯例，允许内联）。
- 集成测试：统一放 `src-tauri/tests/` 目录，按被测模块拆分文件。
- 测试标识：`#[test]`（同步）/ `#[tokio::test]`（异步）。
- 业务代码中禁止出现 `#[cfg(test)]` 之外的测试代码和临时 debug 断言；临时的 `dbg!` / `println!` 调试语句提交前必须清理。

**前端（`src/`）**：

- 测试框架：vitest。
- 测试文件统一命名 `*.test.ts` / `*.test.tsx`，与被测文件同目录放置。
- 测试标识：`describe` / `it` / `test`（来自 vitest 导入，不依赖全局）。
- 业务源码文件中禁止混入测试逻辑；组件内临时的调试 console 提交前清理。

判定口诀：能进测试目录的不内联；能内联的不散落；都不允许污染业务源码。

## 2. 按功能点拆分测试文件（红线）

**禁止把所有测试堆进入口文件。**

- 测试入口文件（`mod.rs` / `index.ts`）仅作模块登记，**不放测试函数**。
- 测试用例必须按「功能点 / 被测单元」拆分到独立文件：
  - 每个文件聚焦一个功能点，文件名与被测对象对应（如 `react_loop.rs` 测 ReAct 循环、`csv_reader.test.ts` 测 CSV 解析的 lib 封装）。
  - 多个测试共享的 fixture 放在同功能点文件内私有；跨功能点复用的 fixture 上提到共享文件（如 `src-tauri/tests/common/` 或前端 `test-utils.ts`）。
- 反对两个极端：既禁止「一个文件装全部」，也禁止「每个测试一个文件」导致碎片化。

## 3. 测试组织与命名

- **目录划分**：
  - Rust：单元测试内联 `#[cfg(test)]`；集成测试 `src-tauri/tests/<module>/`。
  - 前端：与组件同目录的 `*.test.tsx`（组件/ hooks 单测）；`lib` 层 IPC 封装的测试 mock 掉 `invoke`，不发真实 IPC。
- **命名**：测试函数名描述被测行为。Rust 用 `test_<行为>_<预期>`（如 `test_react_loop_stops_on_max_iterations`）；前端用中文或英文描述性 it 文案（如 `it('解析 CSV 首行为表头', ...)`）。
- **断言**：Rust 用 `assert_eq!` / `assert!` / `matches!`；前端用 `expect(...).toBe/...`（vitest）。
- **fixture 复用**：同一功能点内的共享 fixture 用 `#[fixture]` 或普通构造函数 / `beforeEach`；跨功能点复用上提到共享文件。
- **优先级**：核心逻辑（ReAct 循环、分析引擎、数据解析）必须有单元测试；IPC command 层以集成测试覆盖关键路径。

## 4. 提交前自检

新增或移动测试文件后，确认：

```bash
# 运行自检（含测试归口检查）
python .agents/skills/facai-selfcheck/scripts/selfcheck.py --fast

# 运行测试
cargo test --manifest-path src-tauri/Cargo.toml --lib
npm test
```

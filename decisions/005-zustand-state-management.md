# ADR-005: 引入 Zustand 作为状态管理工具

状态: Accepted | 日期: 2026-11-13

## 背景与问题

项目已有少量跨组件状态诉求（首个落点：主题外观 `system.theme`，见 ADR-004 双面主题）。此前主题跟随逻辑是模块级函数直改 DOM，无全局状态载体；后续页面（分析面板、设置等）也会出现跨层共享状态。需要在动手前确定统一的状态管理方案，避免各处各写各的（Context 满天飞或自造事件总线）。

约束：Tauri 2 + React 19 端侧应用（ADR-003），本地优先（ADR-001），偏好轻量、少样板代码、TypeScript 友好；一期全局状态仅 `system.theme` 一个变量。

## 决策

**引入 Zustand 作为全局状态管理工具**：

1. 全局状态统一收口到 `src/stores/` 目录，按业务域拆 store 文件（首个为 system store）
2. 一期全局状态仅包含 `system.theme`，取值 `dark | light | auto`（auto 跟随系统 prefers-color-scheme）
3. 持久化用 Zustand persist 中间件落到 localStorage（用户偏好属"项目自有数据"，符合 ADR-002 双轨存储的 ORM 边界之外的前端偏好层）
4. 主题应用仍由 `src/lib/theme.ts` 负责（同步 html.dark 类），store 只管状态；主题切换 UI 绑定在顶栏工具按钮上，循环切换 auto → light → dark

**解除 ADR-004 第 5 条约束**：原"系统外观自动跟随，暂不做手动切换"升级为"默认 auto、支持手动 dark/light 覆盖"，其余视觉方向不变。

## 备选方案对比

| 方案 | 说明 | 结果 |
|------|------|------|
| Zustand（选定） | 无 Provider、hook 即用、体积极小、persist 中间件内置 | ✅ 样板代码最少，TS 推导自然，契合端侧轻量诉求 |
| Redux Toolkit | 成熟、DevTools 强 | ❌ Provider + slice 样板重，对一期一个变量的规模明显过重 |
| Jotai | 原子化、细粒度 | ❌ 原子模型适合大量派生状态场景；当前状态少且结构简单，收益不明显 |
| Context + useReducer | 零依赖 | ❌ 需手写 Provider/分发/持久化，跨域 store 复用差，无中间件生态，后续状态增多后成本陡增 |

## 理由

1. 样板代码最少：`create` 一个函数即得 hook + 订阅，无 Provider 包裹，与 React 19 兼容良好，代码量与一期"仅一个变量"的规模匹配。
2. 持久化开箱即用：persist 中间件天然满足"主题偏好重启保留"，无需自写 localStorage 胶水。
3. 状态与应用分离更自然：store 管数据、`lib/theme.ts` 管 DOM 副作用，比 Context 方案里"状态 + effect 混在 Provider"更清晰。
4. 不选 Jotai/RTK 的核心差异是规模匹配：当前与可预见的中期状态都是"少量、扁平、按域拆分"的形态，Zustand 的 store 模型即此形态的最短路径；且日后若引入更复杂状态，Zustand 也能承载，不存在被锁死的风险。

## 正面后果

- 后续全局状态（设置项、会话偏好等）有统一归口 `src/stores/`，不再各自造轮子
- 主题手动切换补齐 ADR-004 双面主题的交互闭环，默认 auto 保持零配置体验

## 负面后果与缓解

- 新增一个运行时依赖（~1KB gzip）→ 端侧打包体积影响可忽略
- store 目录可能随时间膨胀 → 约定按业务域一域一文件，禁止单文件巨石 store（后续规则可在 coding-rule 细化）
- localStorage 在 Tauri WebView 中随 WebView 数据目录存储，清缓存会丢偏好 → 属可接受损失；如需强持久化再迁移到 SQLite（ADR-002 轨道）

## 修订记录

| 日期 | 变更 |
|------|------|
| 2026-11-13 | 初次建档；同步解除 ADR-004"暂不做手动切换"约束 |

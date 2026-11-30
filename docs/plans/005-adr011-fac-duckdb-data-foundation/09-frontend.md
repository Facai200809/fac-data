# 步骤 09：前端数据页

> 文件：`src/lib/data.ts`、`src/types/data.ts`、`src/pages/data/import.tsx`、`src/pages/data/tables.tsx`、`src/pages/data/connections.tsx`、`src/router/routes.tsx`
> 依赖：[步骤 08](./08-app-commands.md)（IPC 可用）

---

## 目标

前端数据源管理落地：IPC 归口封装 + 数据导入页实做 + 表浏览/预览页 + 连接注册页；connections 保持"仅注册不导入"。

---

## 模块结构

```
src/
├── lib/data.ts               ← 新增：fac_* commands 归口封装（唯一 invoke 点）
├── types/data.ts             ← 新增：TableDto/QueryTableDto/ImportReportDto/ConnectionDto 镜像
├── pages/data/
│   ├── import.tsx            ← 改造：占位 → 实做
│   ├── tables.tsx            ← 新增：表浏览/预览
│   └── connections.tsx       ← 改造：占位 → 连接 CRUD
└── router/routes.tsx         ← 新增 /data/tables 路由配置项
```

---

## 核心定义

```ts
// lib/data.ts：数据源 IPC 唯一归口（红线：仅 lib 层允许 invoke）
/** 确保项目 .fac 就绪，返回状态（表数/连接数） */
export async function facOpen(workspace: string): Promise<FacStatus>;
/** 表列表 */
export async function facListTables(workspace: string): Promise<TableDto[]>;
/** 表预览（前 N 行） */
export async function facPreviewTable(workspace: string, table: string,
  namespace: TableNamespace, limit?: number): Promise<QueryTableDto>;
/** 导入文件（tauri dialog 选文件 → IPC 导入）——dialog 调用同样封装在此 */
export async function facImportFile(workspace: string,
  opts?: ImportOptions): Promise<ImportReportDto>;
/** 删表 / 连接 CRUD */
export async function facDropTable(workspace: string, table: string,
  namespace: TableNamespace): Promise<void>;
export async function facAddConnection(workspace: string, input: NewConnection): Promise<ConnectionDto>;
export async function facListConnections(workspace: string): Promise<ConnectionDto[]>;
export async function facRemoveConnection(workspace: string, id: string): Promise<void>;
```

页面要点（UI 不定参按用户偏好提取到文件顶部常量并注释）：

- **import.tsx**：拖拽/点击选文件（`tauri-plugin-dialog`，经 lib 封装）→ 模式选择（替换/追加，默认替换）→ 导入结果报告（表名/行数/列数）→ 已导入表列表（复用 facListTables）。高频状态用 Zustand store 还是局部 state：导入是一次性动作，局部 state 即可，不新增全局 store。
- **tables.tsx**：左侧表清单（namespace 分组 badge：origin/derived/metrics + 行数）→ 右侧预览表格（facPreviewTable，斑马纹/滚动条沿用 index.css 既有样式）→ 删表按钮（shadcn Button + Tooltip + 确认 Dialog）。
- **connections.tsx**：连接列表（脱敏字段 + secretState 标记）→ 新增表单（预设服务商下拉，密码字段写"加密存储"说明）→ 删除确认。顶部标注"外部库导入能力下一期开放"。
- 路由：`/data/tables` 加入 routes.tsx 一体化配置（自动同步侧边栏菜单）。

---

## 调用关系

```
pages/data/* ──▶ lib/data.ts ──invoke──▶ app/datasource.rs
pages/data/* ──▶ types/data.ts（仅类型）
components/ui/*（shadcn 现有组件复用：Button/Dialog/Tooltip/Table）
```

---

## 设计要点

1. **IPC 全归口 lib/data.ts**：dialog 插件调用也封装在内，页面零直接插件引用（domain-extra 红线 3）。
2. **错误语义化**：lib 层把 AppError 文本包装为可展示错误（锁冲突提示"数据库正被外部工具占用"），UI 层不裸抛。
3. **预览用既有表格样式**：项目已有滚动条/斑马纹 CSS（index.css），不新造样式体系。
4. **连接页本期不做导入按钮**：defer 范围不掺半完成态交互，防用户误解能力边界。
5. 复用优先：全部用 shadcn/ui 现有组件；表预览若项目已有 artifact 表格组件可复用则直接复用。

---

## 验收

`npm run build` + `npm test`（lib/data.ts 封装层 vitest：mock invoke 验证参数/错误包装）通过；浏览器手测：导入 → 表浏览 → 预览 → 删表全链路。

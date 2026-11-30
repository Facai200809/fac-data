/**
 * 数据源域类型镜像 —— 与 shared/dto/datasource.rs 字段一一对应（camelCase）。
 * 仅类型，零运行时逻辑；改动须与后端 DTO 同步（契约）。
 */

/** 表命名空间（三 schema：origin 导入 / derived 派生 / metrics 指标） */
export type TableNamespace = "origin" | "derived" | "metrics";

/** 列 schema 镜像（ty 为后端推断类型小写：integer/float/boolean/datetime/text/unknown） */
export interface ColumnSchemaDto {
  name: string;
  ty: string;
}

/** 血缘引用（后端 OriginRef 序列化形态） */
export type OriginRef =
  | { type: "file"; path: string; sheet?: string | null }
  | { type: "connection"; connectionId: string }
  | { type: "derived"; from: string[] };

/** 表登记项镜像 */
export interface TableDto {
  name: string;
  namespace: TableNamespace;
  columns: ColumnSchemaDto[];
  rowCount: number;
  origin: OriginRef;
  importedAt: string;
}

/** fac_open 状态（表数/连接数） */
export interface FacStatus {
  tables: number;
  connections: number;
}

/** 导入报告镜像（datasourceId 为登记条目 id） */
export interface ImportReportDto {
  table: string;
  namespace: TableNamespace;
  rowCount: number;
  columns: ColumnSchemaDto[];
  datasourceId: string;
}

/** 数据源登记条目镜像（rowCount 由后端 join tables 现算，表已失效为 null） */
export interface DataSourceDto {
  id: string;
  /** 数据源名称 */
  name: string;
  /** 显示别名（可空；展示侧 alias ?? name） */
  alias: string | null;
  /** 源路径（workspace 相对路径） */
  source: string;
  namespace: TableNamespace;
  /** DuckDB 对应表名 */
  table: string;
  rowCount: number | null;
  /** 最近更新时间（RFC3339） */
  updatedAt: string;
}

/** 只读查询结果镜像 */
export interface QueryTableDto {
  columns: ColumnSchemaDto[];
  rows: Record<string, unknown>[];
  totalMatched: number;
  truncated: boolean;
}

/** 凭证状态：ok（密文可解密）/ broken（盐不匹配或密文损坏，需重新录入） */
export type SecretState = "ok" | "broken";

/** 连接镜像（脱敏：仅非敏感参数 + 凭证状态） */
export interface ConnectionDto {
  id: string;
  kind: string;
  host: string;
  port: number;
  database: string;
  user: string;
  secretState: SecretState;
}

/** 新建连接入参镜像 */
export interface NewConnection {
  kind: string;
  host: string;
  port: number;
  database: string;
  user: string;
  secret?: string;
}

/**
 * 路由与菜单一体化配置 —— 全站导航的唯一数据源。
 *
 * 一处配置，两处消费：
 *   1. src/router/index.tsx 读取本文件生成路由树（HashRouter）
 *   2. src/components/layout/RootLayout.tsx 读取本文件渲染侧边菜单
 *
 * 约定：
 *   - path 一律用绝对路径（菜单 NavLink 直接可用；嵌套路由须以父路径为前缀）
 *   - 分组路由（有 children）不写 element，自动渲染为 Outlet，
 *     进入分组时自动重定向到第一个子路由
 *   - 详情页等不想出现在菜单的页面，设 hidden: true
 */
import type { ReactNode } from "react";
import type { LucideIcon } from "lucide-react";
import {
  LayoutDashboard,
  Database,
  Upload,
  Cable,
  FileSearch,
  FileText,
  MessageSquare,
  Settings,
} from "lucide-react";

import DashboardPage from "@/pages/dashboard";
import ChatPage from "@/pages/chat";
import DataImportPage from "@/pages/data/import";
import ConnectionsPage from "@/pages/data/connections";
import AnalysisPage from "@/pages/analysis";
import ReportPage from "@/pages/report";
import SettingsPage from "@/pages/settings";

export interface AppRoute {
  /** 绝对路径，如 /data/import */
  path: string;
  /** 菜单显示名 */
  title: string;
  /** 菜单图标（lucide-react） */
  icon?: LucideIcon;
  /** 在菜单中隐藏（路由仍可访问，适合详情页） */
  hidden?: boolean;
  /** 页面内容；分组路由省略则渲染为 Outlet */
  element?: ReactNode;
  /** 子路由（分组） */
  children?: AppRoute[];
}

export const appRoutes: AppRoute[] = [
  {
    // 对话入口在 app-dock（不走菜单），导航入口为 dock 的对话按钮
    path: "/chat",
    title: "对话",
    icon: MessageSquare,
    hidden: true,
    element: <ChatPage />,
  },
  {
    path: "/dashboard",
    title: "工作台",
    icon: LayoutDashboard,
    element: <DashboardPage />,
  },
  {
    path: "/data",
    title: "数据",
    icon: Database,
    children: [
      {
        path: "/data/import",
        title: "数据导入",
        icon: Upload,
        element: <DataImportPage />,
      },
      {
        path: "/data/connections",
        title: "数据库连接",
        icon: Cable,
        element: <ConnectionsPage />,
      },
    ],
  },
  {
    path: "/analysis",
    title: "统计分析",
    icon: FileSearch,
    element: <AnalysisPage />,
  },
  {
    path: "/report",
    title: "报告",
    icon: FileText,
    element: <ReportPage />,
  },
  {
    path: "/settings",
    title: "设置",
    icon: Settings,
    element: <SettingsPage />,
  },
];

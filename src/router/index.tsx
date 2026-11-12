/**
 * 路由树生成：读取 routes.tsx 的配置，递归渲染为 react-router 路由。
 * 菜单侧的对应实现见 RootLayout.tsx 的 MenuList。
 */
import type { ReactNode } from "react";
import { HashRouter, Navigate, Route, Routes } from "react-router";

import { appRoutes, type AppRoute } from "./routes";
import { RootLayout } from "@/components/layout/RootLayout";

function renderRouteTree(nodes: AppRoute[]): ReactNode[] {
  return nodes.map((node) => {
    if (node.children?.length) {
      return (
        <Route key={node.path} path={node.path} element={node.element}>
          {/* 进入分组时重定向到第一个子路由 */}
          <Route index element={<Navigate to={node.children[0].path} replace />} />
          {renderRouteTree(node.children)}
        </Route>
      );
    }
    return <Route key={node.path} path={node.path} element={node.element} />;
  });
}

export function AppRouter() {
  const firstPath = appRoutes.find((r) => !r.hidden)?.path ?? "/dashboard";
  return (
    <HashRouter>
      <Routes>
        <Route path="/" element={<RootLayout />}>
          <Route index element={<Navigate to={firstPath} replace />} />
          {renderRouteTree(appRoutes)}
        </Route>
      </Routes>
    </HashRouter>
  );
}

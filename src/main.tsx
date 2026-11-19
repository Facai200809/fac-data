import React from "react";
import ReactDOM from "react-dom/client";
import { Toaster } from "@yusufceng1z/ding-react";
import { AppRouter } from "@/router";
import { TooltipProvider } from "@/components/ui/tooltip";
import { initThemeSync } from "@/lib/theme";
import "./index.css";
import "./main.css";

initThemeSync();

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <TooltipProvider>
      <AppRouter />
      {/* 全局通知：报错 / 警告 / 成功 / tip 统一走 ding toast（报错常驻可关，其余 5s 自动消失） */}
      <Toaster position="top-center" theme="system" />
    </TooltipProvider>
  </React.StrictMode>,
);

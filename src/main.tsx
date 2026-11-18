import React from "react";
import ReactDOM from "react-dom/client";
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
    </TooltipProvider>
  </React.StrictMode>,
);

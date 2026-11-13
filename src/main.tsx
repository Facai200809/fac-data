import React from "react";
import ReactDOM from "react-dom/client";
import { AppRouter } from "@/router";
import { watchSystemTheme } from "@/lib/theme";
import "./index.css";
import "./main.css";

watchSystemTheme();

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <AppRouter />
  </React.StrictMode>,
);

import React from "react";
import ReactDOM from "react-dom/client";
import { listen } from "@tauri-apps/api/event";
import { WeaverPanel } from "./WeaverPanel";
import {
  applyAppearance,
  getStoredAppearance,
  syncAppearanceFromSettings,
  type Appearance,
} from "@/lib/utils/appearance";
import "@/i18n";
import "../App.css";
import "./WeaverPanel.css";

// Its own webview, like the recording pill: it paints its own document.
applyAppearance(getStoredAppearance());
syncAppearanceFromSettings();
listen<Appearance>("appearance-changed", (event) =>
  applyAppearance(event.payload),
);
if (import.meta.env.PROD) {
  window.addEventListener("contextmenu", (e) => e.preventDefault());
}

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <WeaverPanel />
  </React.StrictMode>,
);

import { isTauri } from "@tauri-apps/api/core";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { applyHostAppearance } from "./appearance";
import { App } from "./App";
import { createMockClient } from "./runtime/mock";
import { tauriClient } from "./runtime/tauri";
import "./index.css";

const desktop = isTauri();
const root = createRoot(document.getElementById("root")!);

if (desktop) void applyHostAppearance().catch(console.error);
root.render(
  <StrictMode>
    <div className={desktop ? "h-dvh" : "panel-preview"}>
      <App client={desktop ? tauriClient : createMockClient()} />
    </div>
  </StrictMode>,
);

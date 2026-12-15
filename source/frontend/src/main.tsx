import { isTauri } from "@tauri-apps/api/core";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { applyHostAppearance } from "./appearance";
import { App } from "./App";
import { createMockClient } from "./runtime/mock";
import { tauriClient } from "./runtime/tauri";
import "./index.css";

const desktop = isTauri();
const client = desktop ? tauriClient : createMockClient();
if (desktop) void applyHostAppearance().catch(console.error);
createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <div className={desktop ? "h-dvh" : "panel-preview"}>
      <App client={client} />
    </div>
  </StrictMode>,
);

import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { createMockClient } from "./runtime/mock";
import "./index.css";

const root = createRoot(document.getElementById("root")!);

root.render(
  <StrictMode>
    <div className="panel-preview">
      <App client={createMockClient()} />
    </div>
  </StrictMode>,
);

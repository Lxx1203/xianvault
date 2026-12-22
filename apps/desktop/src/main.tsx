import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "@xianvault/ui/styles.css";
import { App } from "./App";

const root = document.getElementById("root");
if (!root) {
  throw new Error("缺少 React 挂载节点 #root");
}

createRoot(root).render(
  <StrictMode>
    <App />
  </StrictMode>,
);

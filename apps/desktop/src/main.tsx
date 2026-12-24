import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import "@xianvault/ui/styles.css";
import { App } from "./App";
import { QuickSearch } from "./QuickSearch";

const root = document.getElementById("root");
if (!root) {
  throw new Error("缺少 React 挂载节点 #root");
}

// 快捷窗口不能挂载 App，主窗口启动时会主动锁定密码库。
const Root = isTauri() && getCurrentWindow().label.startsWith("quick-") ? QuickSearch : App;
createRoot(root).render(
  <StrictMode>
    <Root />
  </StrictMode>,
);

import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";
import tauriConfig from "./src-tauri/tauri.conf.json" with { type: "json" };

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    host: "localhost",
    port: 1420,
    strictPort: true,
    // 开发窗口直接访问 Vite，由开发服务器发送 CSP。
    headers: { "Content-Security-Policy": tauriConfig.app.security.devCsp },
    watch: { ignored: ["**/src-tauri/**"] },
  },
});

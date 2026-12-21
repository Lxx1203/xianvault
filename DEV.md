# XianVault 开发记录

按完成日期倒序记录已实现的功能、工程改动和验证结果。

## 2026-12-21 · 工程初始化

- 搭建 pnpm 和 Cargo 工作区，统一桌面应用与共享模块的开发、构建和检查命令。
- 接通 Tauri 2、Vite、React 和 TypeScript。桌面端可启动并显示静态主窗口，未开放业务命令。
- 建立共享界面组件，预留类型、工具及 Rust 密码库核心、加密和存储模块。当前尚未实现密码管理功能。
- 配置 GitHub Actions，仅在推送到 `main` 时运行 Windows、macOS 和 Linux 的检查、测试与构建。

已在 macOS 验证桌面应用构建和启动，TypeScript 类型检查、Rust 格式检查和 Clippy 均通过。`cargo test` 执行成功，当前有 0 个测试用例。Windows 和 Linux 尚未实测。

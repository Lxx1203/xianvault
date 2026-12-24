# XianVault

桌面密码管理器的初始工程，采用 Tauri 2、Rust、React 和 TypeScript。桌面端支持系统托盘常驻。当前没有密码库、凭据存储或加密功能，不能用于保管密码。

[开发记录（DEV.md）](DEV.md) 按日期汇总已完成的功能、工程变更和各平台的验证情况。

## 本地启动

建议使用 Node.js 24、pnpm 12.29.0 和稳定版 Rust（至少 1.92）。桌面构建还需安装对应平台的 [Tauri 2 系统依赖](https://v2.tauri.app/start/prerequisites/)。

在仓库根目录运行以下命令。

```sh
pnpm install --frozen-lockfile
pnpm dev
```

`pnpm dev` 会启动 Vite 和 Tauri。仅预览前端时可单独运行 `pnpm dev:web`，访问 <http://localhost:1420>。这两个命令共用端口，请勿同时运行。

## 系统托盘

桌面端启动时显示主窗口和托盘图标。关闭主窗口后，XianVault 会隐藏窗口并继续运行。选择托盘菜单中的「退出 XianVault」可完全退出。若创建托盘失败，关闭主窗口时会直接退出。

- Windows 和 macOS 可左键单击托盘图标恢复并聚焦主窗口，右键打开菜单，选择「显示主窗口」或「隐藏主窗口」。macOS 的托盘图标位于菜单栏，点击程序坞图标也可恢复窗口。
- Linux 需要支持 AppIndicator 的桌面环境，使用托盘菜单显示或隐藏主窗口。
- `pnpm dev:web` 仅预览网页，不提供系统托盘。

## 工作区

| 目录 | 当前内容 |
| --- | --- |
| `apps/desktop/src` | React 入口，挂载共享窗口组件 |
| `apps/desktop/src-tauri` | Rust 启动入口、系统托盘、主窗口配置和权限清单，未注册业务命令 |
| `crates/vault-core` | 预留密码库操作与会话管理 |
| `crates/crypto`、`crates/storage` | 分别预留密码学库封装和密文存储 |
| `packages/ui` | 共享窗口组件和样式 |
| `packages/types`、`packages/utils` | 共享类型与工具的空模块 |

三个 Rust 库独立参与 Cargo 工作区检查，暂未接入桌面进程。[浏览器扩展](apps/extension/README.md)和[本地助手](crates/native-messaging/README.md)仅预留目录。

## 构建与检查

| 命令 | 用途 |
| --- | --- |
| `pnpm build` | 先构建前端，再生成 `target/release/` 下的桌面可执行文件，跳过安装包 |
| `pnpm build:web` | 仅构建前端到 `apps/desktop/dist/` |
| `pnpm typecheck` | 检查所有 TypeScript 包 |
| `cargo fmt --all --check` | 检查 Rust 格式 |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | 检查所有 Rust 目标 |
| `cargo test --workspace --locked` | 编译并运行测试入口，目前没有业务测试用例 |

[GitHub Actions](.github/workflows/ci.yml) 仅在推送到 `main` 时检查并构建 Windows、macOS 和 Linux 版本。创建或更新拉取请求不会触发构建，合并到 `main` 后会触发。

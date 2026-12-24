# XianVault

XianVault 是基于 Tauri 2、Rust、React 和 TypeScript 的本地桌面密码管理器。支持离线创建和解锁密码库、管理登录信息、生成密码和 TOTP 动态验证码、加密备份与恢复。应用常驻托盘时，可通过全局快捷键搜索和复制账号信息。无需注册。

当前为开发版，尚未经过独立安全审计。建议先用虚构账号验证保存、重启与恢复。详见[开发规划](dev_markdown/2026_12_21桌面密码管理器开发规划.md)和[开发记录](DEV.md)。

## 本地启动

建议使用 Node.js 24、pnpm 12.29.0 和稳定版 Rust（至少 1.92）。桌面构建还需安装对应平台的 [Tauri 2 系统依赖](https://v2.tauri.app/start/prerequisites/)。macOS 版使用 Xcode 工具链中的 `swiftc` 编译触控 ID 模块，最低系统版本为 macOS 10.15，以支持 [CryptoKit](https://developer.apple.com/documentation/cryptokit/secureenclave/p256/keyagreement/privatekey)。

在仓库根目录运行以下命令。

```sh
pnpm install --frozen-lockfile
pnpm dev
```

`pnpm dev` 会启动 Vite 和 Tauri。仅预览前端时可单独运行 `pnpm dev:web`，访问 <http://localhost:1420>。网页预览无法访问密码库。两个命令共用端口，请勿同时运行。

## 系统托盘

桌面端启动时显示主窗口和托盘图标。关闭主窗口时，XianVault 会隐藏窗口并继续运行。**隐藏窗口不会立即锁定密码库**，空闲锁定和剪贴板计时仍会继续。需要立即锁定时，请先按 ⌘ L（macOS）或 Ctrl + L（Windows / Linux）。

选择托盘菜单中的「退出 XianVault」可完全退出。若创建托盘失败，关闭主窗口时会直接退出。

- Windows 和 macOS 可左键单击托盘图标恢复并聚焦主窗口，右键打开菜单，选择「显示主窗口」或「隐藏主窗口」。macOS 的托盘图标位于菜单栏，点击程序坞图标也可恢复窗口。
- Linux 需要支持 AppIndicator 的桌面环境，使用托盘菜单显示或隐藏主窗口。
- `pnpm dev:web` 仅预览网页，不提供系统托盘和快捷搜索。

## 快捷搜索

在 XianVault 运行期间按 **⌥⌘K**（macOS）或 **Ctrl + Alt + K**（Windows / Linux X11），也可以选择托盘菜单或主窗口左下角的「快捷搜索」。如果系统不支持或快捷键注册失败，仍可用这两个入口。Linux 的全局快捷键依赖 X11，在 Wayland 下可能无法唤起。

密码库已锁定时，先在主窗口解锁。已开启触控 ID 且系统可用时会自动请求一次指纹验证，也可以使用主密码。解锁后自动打开快捷搜索。若主窗口原本隐藏，解锁或按 Esc 取消后会回到托盘。等待解锁时关闭主窗口或从托盘选择「隐藏主窗口」，会取消这次快捷搜索。下次显示主窗口时仍需解锁。首次使用时请先创建密码库。

| 快捷搜索操作 | 按键 |
| --- | --- |
| 按网站、标题、账号、分类或标签查找 | 直接输入搜索词 |
| 选择上一条或下一条 | ↑ / ↓ |
| 复制密码 | Enter 或双击条目 |
| 复制用户名 | Shift + Enter |
| 关闭快捷搜索 | Esc |

复制成功或窗口失焦后，快捷搜索会关闭。锁定或切换密码库也会关闭旧的搜索窗口。复制沿用主窗口的剪贴板清理计时，关闭搜索不会立即锁库。

## 使用本地密码库

1. 选择至少 10 个字符的主密码，输入两次并创建密码库。**主密码无法找回**，单独持有备份也无法恢复。
2. 点击「新建」，填写标题和密码，按需添加网址、用户名、分类、标签和备注。同一网站可保存多个账号。编辑时将密码留空可保留原密码。删除前可在确认框中核对标题、用户名和网址。
3. 按网站、账号、分类或标签搜索，用方向键选择条目。密码默认隐藏，主动显示后会在 30 秒后或窗口失焦时隐藏。
4. 在「设置」中切换浅色或深色主题、修改主密码、调整空闲锁定和剪贴板计时。默认空闲 5 分钟自动锁定，默认复制后 30 秒尝试清理剪贴板。

| 主窗口操作 | macOS | Windows / Linux |
| --- | --- | --- |
| 搜索 | ⌘ K 或 ⌘ F | Ctrl + K 或 Ctrl + F |
| 新建 | ⌘ N | Ctrl + N |
| 复制当前条目的密码 | ⌘ C | Ctrl + C |
| 锁定 | ⌘ L | Ctrl + L |

打开设置、新建、编辑或删除确认弹窗时，锁定快捷键仍然有效。锁定会关闭弹窗并丢弃未保存的编辑。

选中文本时保留系统复制行为。使用应用的复制按钮或密码复制快捷键时，Rust 直接写入系统剪贴板。定时清理、锁定或正常退出前会核对剪贴板内容，系统剪贴板历史仍可能保留副本。Linux 只能按文本比对，无法区分再次复制的相同内容。

## 动态验证码（TOTP）

1. 在网站的两步验证设置中选择手动输入密钥。新建或编辑登录信息，在「验证码」栏粘贴网站提供的 Base32 密钥或 `otpauth://totp/` 链接，保存条目。
2. 在主窗口选中条目，查看动态验证码和剩余秒数。点击旁边的复制按钮，将验证码填回网站完成验证。若验证码连续无效，请核对系统时间和网站提供的参数。
3. 需要更新时，在编辑窗口选择「更换密钥」或「移除」，保存后生效。移除前请确认仍能登录网站。在本地移除密钥不会关闭网站的两步验证。

直接输入密钥时，默认使用 SHA1、6 位数字和 30 秒周期。链接可指定 SHA1、SHA256 或 SHA512，6 位或 8 位数字，周期为 15 至 120 秒。密钥支持大小写和分组空格。当前不支持扫描二维码或基于计数器的 HOTP。

验证码到期自动更新，窗口失焦、打开弹窗或锁定后隐藏。复制时应用重新计算当前验证码，在验证码到期或达到剪贴板清理时间后尝试清理，以先到者为准。快捷搜索不显示或复制验证码。

**版本兼容性**　新版可直接打开旧库和恢复旧备份。密钥随条目加密保存并包含在加密备份里。含 TOTP 的密码库和备份需要使用支持 TOTP 的版本打开。请将网站提供的备用恢复码另行保管。

## 触控 ID 快速解锁（macOS）

1. 在支持触控 ID 的 Mac 上录入指纹。用主密码打开密码库，前往「设置 → 触控 ID」，打开「使用触控 ID 解锁」，输入当前主密码，再按系统提示验证指纹。每个库需要单独开启。
2. 按 ⌘ L 锁定。点击解锁页的触控 ID 按钮，或按 ⌥⌘K 唤起快捷搜索。取消验证、暂时无法使用指纹或验证失败时，仍可输入主密码。
3. 系统暂时无法验证指纹时，解锁页会隐藏触控 ID 按钮。已授权的密码库仍可用主密码解锁，再到「设置 → 触控 ID」关闭授权。修改主密码也会撤销当前库的授权。增删系统指纹后，使用主密码解锁，关闭并重新开启触控 ID。

触控 ID 默认关闭。请仅在信任当前 macOS 用户已录入的全部指纹时启用。应用通过 [Apple 安全隔区](https://developer.apple.com/documentation/security/protecting-keys-with-the-secure-enclave) 和[当前指纹集访问控制](https://developer.apple.com/documentation/security/secaccesscontrolcreateflags/biometrycurrentset) 保护设备密钥。库中只额外保存设备句柄和加密封装的数据密钥，应用不保存主密码或指纹。加密备份不包含设备授权，恢复到新库后需重新开启。**请妥善记住主密码。**

## 备份与恢复

- 在「设置 → 备份与恢复」中导出新的 `.xvbackup` 文件。已有文件不会被覆盖，请选择新文件名。
- 将备份复制到目标电脑，从创建页、解锁页或设置中选择恢复，输入**生成备份时的主密码**，再选择文件。应用先验证整个备份和每条记录，成功后才写入新库并切换。原库保留，可在锁定后从下拉列表切回。
- 修改主密码只重新保护当前库的数据密钥。既有备份不受影响。请妥善保管旧备份，若怀疑凭据已经泄露，应同时更换相关网站的密码。

密码库保存在应用本地数据目录的 `vaults` 子目录。macOS 下为 `~/Library/Application Support/app.xianvault.desktop/vaults`。该目录的 `settings.json` 只记录当前库文件名、主题与计时设置。

## 实现与保护范围

| 目录 | 职责 |
| --- | --- |
| `apps/desktop/src` | 建库、解锁、三栏主窗口、快捷搜索、编辑及设置 |
| `apps/desktop/src-tauri` | [窗口权限](https://v2.tauri.app/security/capabilities/)、[内容安全策略](https://v2.tauri.app/security/csp/)、系统托盘、全局快捷键、会话和系统剪贴板 |
| `crates/vault-core` | 备份格式、恢复校验、条目操作、内存搜索、密码生成及 [TOTP 动态验证码](crates/vault-core/src/totp.rs) |
| `crates/crypto` | [Argon2id](https://www.rfc-editor.org/rfc/rfc9106.html#section-4) 派生保护密钥，封装随机数据密钥和 [XChaCha20-Poly1305](https://doc.libsodium.org/secret-key_cryptography/aead/chacha20-poly1305/xchacha20-poly1305_construction) 认证加密 |
| `crates/storage` | SQLite 密文存储、事务、一致性快照、版本及写入冲突检查 |
| `packages/ui`、`packages/types` | 共享样式、品牌组件和 TypeScript 类型 |

SQLite 保存加密条目、随机标识和受保护的库头。锁定会释放 Rust 侧密钥及条目缓存、清空界面并拒绝旧会话请求。加密主要保护静态数据，无法防止已控制设备的恶意程序读取解锁后的凭据。浏览器扩展、本地助手和同步不在当前版本内。

## 构建与检查

| 命令 | 用途 |
| --- | --- |
| `pnpm build` | 构建前端并生成 `target/release/` 下的桌面可执行文件，跳过安装包 |
| `pnpm --filter @xianvault/desktop tauri build --bundles app -- --locked` | 在 macOS 上生成 `target/release/bundle/macos/XianVault.app` |
| `pnpm build:web` | 构建前端到 `apps/desktop/dist/` |
| `pnpm typecheck` | 检查所有 TypeScript 包 |
| `pnpm test:web` | 运行 IPC 与主窗口组件测试，检查会话、弹窗、触控 ID、动态验证码、快捷搜索和复制请求 |
| `cargo fmt --all --check` | 检查 Rust 格式 |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | 检查所有 Rust 目标 |
| `cargo test --workspace --locked` | 运行 Rust 单元测试和[密码库生命周期集成测试](crates/vault-core/tests/lifecycle.rs) |

[GitHub Actions](.github/workflows/ci.yml) 在推送到 `main` 时检查并构建 Windows、macOS 和 Linux 版本。创建或更新拉取请求不会触发构建。

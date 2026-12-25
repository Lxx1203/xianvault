import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { Preferences, Summary, Theme } from "@xianvault/types";
import { Logo } from "@xianvault/ui";
import { useActivity } from "./useActivity";
import { Access } from "./Access";
import { BackupReminder } from "./BackupReminder";
import { IntegrityNotice } from "./IntegrityNotice";
import { Settings } from "./Settings";
import { Workspace } from "./Workspace";
import { client, lock, openQuick, quickShortcut, type Client, type Opened, type Status } from "./ipc";
import { touchIdFor } from "./touchId";
import "./app.css";

type Screen = Opened | { status: Status; entries?: undefined };

function useDocumentTheme(theme: Theme) {
  useLayoutEffect(() => {
    document.documentElement.dataset.theme = theme;
  }, [theme]);
}

export function App() {
  return isTauri() && getCurrentWindow().label === "main" ? <MainWindow /> : <Preview />;
}

function MainWindow() {
  const [screen, setScreen] = useState<Screen>();
  const [error, setError] = useState("");
  const [quickUnlock, setQuickUnlock] = useState(false);
  // 验证期间也可能收到快捷搜索请求。完成时读取第一次唤起前的窗口状态。
  const returnToTray = useRef<boolean | undefined>(undefined);
  const session = useRef<{ epoch: number; canUnlock: boolean } | undefined>(undefined);
  const pending = useRef(false);
  const relock = useRef(false);
  const shown = useRef(false);

  // 等 VaultScreen 的布局效果应用主题，启动失败时也必须显示重试入口。
  // 仅首次启动显示，后台锁库不能把托盘里的窗口重新弹出。
  useEffect(() => {
    if (shown.current || (!screen && !error)) return;
    shown.current = true;
    void getCurrentWindow().show().catch(() => setError("无法显示主窗口，请从托盘重新打开。"));
  }, [screen, error]);

  const clearQuick = useCallback(() => {
    const wasHidden = returnToTray.current;
    returnToTray.current = undefined;
    setQuickUnlock(false);
    return wasHidden;
  }, []);

  const show = useCallback((next: Screen) => {
    const canUnlock = !next.entries && !!next.status.vaultName;
    session.current = { epoch: next.status.session, canUnlock };
    if (!canUnlock) clearQuick();
    setScreen(next);
  }, [clearQuick]);

  const quick = useCallback((next: number | null) => {
    const hideMain = clearQuick() ?? false;
    if (next === null && !hideMain) return;
    void openQuick(next, hideMain).catch(() => {
      setError(next === null ? "无法隐藏主窗口。" : "无法打开快捷搜索，请使用主窗口搜索。");
    });
  }, [clearQuick]);

  const unlocked = useCallback((opened: Opened) => {
    // 快捷解锁遇到完整性警告时保留主窗口，不自动切回托盘。
    if (!opened.integrityWarning && returnToTray.current !== undefined) quick(opened.status.session);
    show(opened);
  }, [quick, show]);

  const reset = useCallback(async () => {
    if (pending.current) return;
    pending.current = true;
    // 若解锁中的会话失效，取消这次快捷搜索，不能在新会话中重复弹出验证。
    if (session.current?.canUnlock && returnToTray.current !== undefined) quick(null);
    session.current = undefined;
    setScreen(undefined);
    setError("");
    try {
      // 系统通知可能在上一条锁定命令返回前使其会话编号失效。
      do {
        relock.current = false;
        const status = await lock();
        if (!relock.current) show({ status });
      } while (relock.current);
    } catch {
      setError("无法连接本地密码库，请重试或退出应用。");
    } finally {
      pending.current = false;
    }
  }, [quick, show]);

  useEffect(() => {
    let active = true;
    const subscriptions = [
      listen("system-lock", () => {
        if (!active) return;
        if (pending.current) relock.current = true;
        else void reset();
      }),
      listen<number>("vault-locked", event => {
        if (active && session.current?.epoch === event.payload) void reset();
      }),
      listen<boolean>("quick-unlock", event => {
        if (!active || session.current?.canUnlock === false) return;
        returnToTray.current ??= event.payload;
        setQuickUnlock(true);
      }),
      listen("quick-cancel", () => {
        // 已由原生端隐藏，无需再次隐藏。使正在等待的指纹和主密码请求一并失效。
        if (!active || returnToTray.current === undefined) return;
        clearQuick();
        if (session.current?.canUnlock) void reset();
      }),
      listen("quick-error", () => {
        if (active) setError("无法打开快捷搜索，请使用主窗口搜索。");
      }),
    ];
    void Promise.all(subscriptions).then(() => {
      if (active) void reset();
    }).catch(() => {
      if (active) setError("无法接收锁定通知，请重新启动应用。");
    });
    return () => {
      active = false;
      session.current = undefined;
      subscriptions.forEach(subscription => void subscription.then(stop => stop()).catch(() => {}));
    };
  }, [clearQuick, reset]);

  const epoch = screen?.status.session;
  const call = useMemo(() => epoch === undefined ? null :
    client(epoch, () => session.current?.epoch === epoch, reset), [epoch, reset]);

  if (!screen || !call) {
    return (
      <main className="startup">
        <Logo size={44} />
        {error && <>
          <p role="alert">{error}</p>
          <button className="btn" onClick={() => location.reload()}>重试</button>
        </>}
      </main>
    );
  }

  // Discard the entire React subtree (including forms and search) on lock or restore.
  return <>
    <VaultScreen key={epoch} screen={screen} call={call} onLock={reset} onOpen={show}
      onUnlock={unlocked} quickUnlock={quickUnlock && !!screen.status.vaultName && !screen.entries} onQuick={quick} />
    {error && <button role="alert" className="app-alert" onClick={() => setError("")}>{error} ×</button>}
  </>;
}

function VaultScreen({ screen, call, onLock, onOpen, onUnlock, quickUnlock, onQuick }: {
  screen: Screen;
  call: Client;
  onLock: () => void;
  onOpen: (opened: Opened) => void;
  onUnlock: (opened: Opened) => void;
  quickUnlock: boolean;
  onQuick: (session: number | null) => void;
}) {
  const [entries, setEntries] = useState(screen.entries);
  const [warning, setWarning] = useState(screen.entries ? screen.integrityWarning : null);
  const [backupDue, setBackupDue] = useState(screen.entries ? screen.backupDue : false);
  const [trashCount, setTrashCount] = useState(screen.entries ? screen.trashCount : 0);
  const [lastBackup, setLastBackup] = useState(screen.entries ? screen.lastBackup : null);
  const [savedPreferences, setSavedPreferences] = useState(screen.status.preferences);
  const [pendingTheme, setPendingTheme] = useState<Theme>();
  const preferences = pendingTheme ? { ...savedPreferences, theme: pendingTheme } : savedPreferences;
  const [name, setName] = useState(screen.status.vaultName);
  const [settings, setSettings] = useState(false);
  const [shortcut, setShortcut] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [filtered, setFiltered] = useState<Summary[]>([]);
  const [error, setError] = useState("");
  const touchId = useMemo(() => touchIdFor(call, screen.status.vaults, name, onUnlock),
    [call, screen.status.vaults, name, onUnlock]);

  useDocumentTheme(preferences.theme);
  useActivity(!!entries, () => call("activity", {}));

  useEffect(() => {
    if (screen.entries) void quickShortcut().then(setShortcut).catch(() => {});
  }, [screen.entries]);

  useEffect(() => {
    if (!query || !entries) return;
    let active = true;
    void call("search", { query }).then(results => {
      if (active) setFiltered(results);
    }).catch((reason: Error) => {
      if (active) setError(reason.message);
    });
    return () => { active = false; };
  }, [call, entries, query]);

  function refresh(next: Summary[]) {
    setFiltered([]);
    setEntries(next);
  }

  async function changeTrash(action: "delete" | "restoreEntry" | "purge", id: string) {
    const result = await call(action, { id });
    refresh(result.entries);
    setTrashCount(result.trashCount);
  }

  async function backup() {
    if (warning === "damaged") throw new Error("部分条目无法读取，不能导出不完整的备份。请从已有备份恢复到新库。");
    if (warning) throw new Error("请先在主窗口核对条目并建立完整性校验，再导出备份。");
    const result = await call("backup", {});
    if (result) {
      setLastBackup(result.savedAt);
      setBackupDue(false);
    }
    return result;
  }

  async function backupNow() {
    const result = await backup();
    if (result && !result.recorded) setError("加密备份已保存，但未能记录备份时间。");
  }

  async function snoozeBackup() {
    const saved = await call("snoozeBackup", {});
    setBackupDue(false);
    if (!saved) setError("无法保存提醒设置，重启应用后可能再次提醒。");
  }

  function verifyBackup(password: string) {
    return call("verifyBackup", { password });
  }

  async function configure(value: Preferences) {
    // 立即预览主题。保存失败时清除预览，恢复上次成功保存的外观。
    if (value.theme !== savedPreferences.theme) setPendingTheme(value.theme);
    try {
      if (!await call("configure", { preferences: value })) throw new Error("无法保存设置，请重试。");
      setSavedPreferences(value);
    } finally {
      setPendingTheme(undefined);
    }
  }

  const themeControl = {
    theme: preferences.theme,
    themePending: pendingTheme !== undefined,
    onTheme(theme: Theme) {
      if (pendingTheme || theme === savedPreferences.theme) return;
      setError("");
      void configure({ ...savedPreferences, theme }).catch((reason: Error) => setError(reason.message));
    },
  };

  async function restore(password: string) {
    const result = await call("restore", { password });
    if (result) onOpen(result);
    return Boolean(result);
  }

  return <div className={warning || backupDue ? "with-notice" : undefined}>
    {warning && <IntegrityNotice warning={warning} damagedCount={screen.entries ? screen.damagedCount : 0} onConfirm={async () => {
      if (!await call("confirmRecords", {})) throw new Error("无法保存校验信息，请重试。");
      setWarning(null);
    }} />}
    {!warning && backupDue && <BackupReminder lastBackup={lastBackup} onBackup={backupNow} onSnooze={snoozeBackup} />}
    {entries && name ? (
      <Workspace {...themeControl} recordsReadOnly={!!warning}
        entries={entries} matches={query ? filtered : entries}
        query={query} onQuery={text => { setFiltered([]); setQuery(text); }}
        onDetail={id => call("detail", { id })}
        onReveal={id => call("reveal", { id })}
        onTotp={id => call("totp", { id })}
        onCopy={async (id, field) => { await call("copy", { id, field }); }}
        onSave={async input => {
          const saved = await call("save", { input });
          refresh(saved.entries);
          return saved.id;
        }}
        trashCount={trashCount} onListTrash={() => call("trash", {})}
        onDelete={id => changeTrash("delete", id)}
        onRestoreEntry={id => changeTrash("restoreEntry", id)}
        onPurge={id => changeTrash("purge", id)}
        onGenerate={options => call("generate", { options })}
        onLock={onLock} settingsOpen={settings} onSettings={() => setSettings(true)}
        shortcut={shortcut} onQuick={() => onQuick(screen.status.session)}
      />
    ) : (
      <Access {...themeControl} touchId={touchId}
        onCancelQuick={quickUnlock && name ? () => onQuick(null) : undefined}
        vaultName={name} vaults={screen.status.vaults} onSwitch={setName}
        onCreate={async password => onOpen(await call("create", { password }))}
        onUnlock={async password => {
          if (!name || !screen.status.vaults.includes(name)) throw new Error("请选择现有的密码库。");
          onUnlock(await call("unlock", { name, password }));
        }}
        onRestore={restore} onVerifyBackup={verifyBackup}
      />
    )}
    {settings && name && (
      <Settings
        preferences={preferences} onPreferences={configure} touchId={touchId}
        onChangePassword={async (current, password) => {
          if (!await call("changePassword", { current, password })) throw new Error("修改主密码失败，请重试。");
        }}
        onBackup={backup} lastBackup={lastBackup} onVerifyBackup={verifyBackup}
        onRestore={restore} onClose={() => setSettings(false)}
      />
    )}
    {error && <button role="alert" className="app-alert" onClick={() => setError("")}>{error} ×</button>}
  </div>;
}

// 网页预览无法访问 Rust，仅在浏览器中记住主题。
const previewThemeKey = "xianvault.preview.theme";

function Preview() {
  const [theme, setTheme] = useState<Theme>(() => {
    try {
      return window.localStorage.getItem(previewThemeKey) === "dark" ? "dark" : "light";
    } catch {
      return "light";
    }
  });
  useDocumentTheme(theme);

  function changeTheme(value: Theme) {
    setTheme(value);
    try {
      window.localStorage.setItem(previewThemeKey, value);
    } catch {
      // 浏览器禁用存储时，仍可在本页切换。
    }
  }

  const unavailable = async (): Promise<never> => { throw new Error("请在桌面应用中操作。"); };
  return <>
    <Access vaultName={null} vaults={[]} onSwitch={() => {}} theme={theme} onTheme={changeTheme}
      onCreate={unavailable} onUnlock={unavailable} onRestore={unavailable} onVerifyBackup={unavailable} />
    <p className="app-alert">网页预览仅展示界面，请运行 pnpm dev 使用桌面密码库。</p>
  </>;
}

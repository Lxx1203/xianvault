import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { Preferences, Summary } from "@xianvault/types";
import { Logo } from "@xianvault/ui";
import { useActivity } from "./useActivity";
import { Access } from "./Access";
import { Settings } from "./Settings";
import { Workspace } from "./Workspace";
import { client, lock, openQuick, quickShortcut, type Client, type Opened, type Status } from "./ipc";
import "./app.css";

interface Screen {
  status: Status;
  entries?: Summary[];
}

export function App() {
  const [screen, setScreen] = useState<Screen>();
  const [error, setError] = useState("");
  // undefined 表示普通解锁。快捷搜索唤起时保留主窗口之前的可见状态。
  const [returnToTray, setReturnToTray] = useState<boolean>();
  const session = useRef<number | undefined>(undefined);
  const pending = useRef(false);

  const show = useCallback((next: Screen) => {
    session.current = next.status.session;
    if (next.entries || !next.status.vaultName) setReturnToTray(undefined);
    setScreen(next);
  }, []);

  const reset = useCallback(async () => {
    if (pending.current) return;
    pending.current = true;
    session.current = undefined;
    setScreen(undefined);
    setError("");
    try {
      show({ status: await lock() });
    } catch {
      setError("无法连接本地密码库，请重试或退出应用。");
    } finally {
      pending.current = false;
    }
  }, [show]);

  useEffect(() => {
    if (!isTauri()) return;
    let active = true;
    const subscriptions = [
      listen<number>("vault-locked", event => {
        if (active && session.current === event.payload) void reset();
      }),
      listen<boolean>("quick-unlock", event => {
        if (active) setReturnToTray(previous => previous ?? event.payload);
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
      subscriptions.forEach(subscription => void subscription.then(stop => stop()).catch(() => {}));
    };
  }, [reset]);

  const epoch = screen?.status.session;
  const call = useMemo(() => epoch === undefined ? null :
    client(epoch, () => session.current === epoch, reset), [epoch, reset]);

  if (!isTauri()) return <Preview />;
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

  function quick(next: number | null) {
    setReturnToTray(undefined);
    if (next === null && !returnToTray) return;
    void openQuick(next, returnToTray ?? false).catch(() => {
      setError(next === null ? "无法隐藏主窗口。" : "无法打开快捷搜索，请使用主窗口搜索。");
    });
  }

  // Discard the entire React subtree (including forms and search) on lock or restore.
  return <>
    <VaultScreen key={epoch} screen={screen} call={call} onLock={reset} onOpen={show}
      quickUnlock={returnToTray !== undefined && !!screen.status.vaultName && !screen.entries} onQuick={quick} />
    {error && <button role="alert" className="app-alert" onClick={() => setError("")}>{error} ×</button>}
  </>;
}

function VaultScreen({ screen, call, onLock, onOpen, quickUnlock, onQuick }: {
  screen: Screen;
  call: Client;
  onLock: () => void;
  onOpen: (opened: Opened) => void;
  quickUnlock: boolean;
  onQuick: (session: number | null) => void;
}) {
  const [entries, setEntries] = useState(screen.entries);
  const [preferences, setPreferences] = useState(screen.status.preferences);
  const [name, setName] = useState(screen.status.vaultName);
  const [settings, setSettings] = useState(false);
  const [shortcut, setShortcut] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [filtered, setFiltered] = useState<Summary[]>([]);
  const [error, setError] = useState("");

  useLayoutEffect(() => {
    document.documentElement.dataset.theme = preferences.theme;
  }, [preferences.theme]);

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

  async function configure(value: Preferences) {
    await call("configure", { preferences: value });
    setPreferences(value);
  }

  async function restore(password: string) {
    const result = await call("restore", { password });
    if (result) onOpen(result);
    return Boolean(result);
  }

  return <>
    {entries && name ? (
      <Workspace
        vaultName={name} entries={entries} matches={query ? filtered : entries}
        query={query} onQuery={text => { setFiltered([]); setQuery(text); }}
        onDetail={id => call("detail", { id })}
        onReveal={id => call("reveal", { id })}
        onCopy={async (id, field) => { await call("copy", { id, field }); }}
        onSave={async input => {
          const saved = await call("save", { input });
          refresh(saved.entries);
          return saved.id;
        }}
        onDelete={async id => refresh(await call("delete", { id }))}
        onGenerate={options => call("generate", { options })}
        onLock={onLock} settingsOpen={settings} onSettings={() => setSettings(true)}
        shortcut={shortcut} onQuick={() => onQuick(screen.status.session)}
      />
    ) : (
      <Access key={quickUnlock ? "quick" : "normal"}
        onCancelQuick={quickUnlock && name ? () => onQuick(null) : undefined}
        vaultName={name} vaults={screen.status.vaults} onSwitch={setName}
        theme={preferences.theme}
        onTheme={theme => {
          void configure({ ...preferences, theme }).catch((reason: Error) => setError(reason.message));
        }}
        onCreate={async password => onOpen(await call("create", { password }))}
        onUnlock={async password => {
          if (!name) return;
          const opened = await call("unlock", { name, password });
          onOpen(opened);
          if (quickUnlock) onQuick(opened.status.session);
        }}
        onRestore={restore}
      />
    )}
    {settings && name && (
      <Settings
        preferences={preferences} vaultName={name} onPreferences={configure}
        onChangePassword={async (current, password) => {
          await call("changePassword", { current, password });
        }}
        onBackup={() => call("backup", {})} onRestore={restore} onClose={() => setSettings(false)}
      />
    )}
    {error && <button role="alert" className="app-alert" onClick={() => setError("")}>{error} ×</button>}
  </>;
}

// The Vite-only preview cannot access the Rust process. Never store credentials in the browser.
function Preview() {
  const [theme, setTheme] = useState<Preferences["theme"]>("light");
  useLayoutEffect(() => { document.documentElement.dataset.theme = theme; }, [theme]);
  const unavailable = async (): Promise<never> => { throw new Error("请在桌面应用中操作。"); };
  return <>
    <Access vaultName={null} vaults={[]} onSwitch={() => {}} theme={theme} onTheme={setTheme}
      onCreate={unavailable} onUnlock={unavailable} onRestore={unavailable} />
    <p className="app-alert">网页预览仅展示界面，请运行 pnpm dev 使用桌面密码库。</p>
  </>;
}

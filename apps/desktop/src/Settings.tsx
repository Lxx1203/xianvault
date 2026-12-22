import { useEffect, useRef, useState } from "react";
import {
  Archive, Clipboard, Download, KeyRound, Moon, ShieldCheck, SlidersHorizontal, Sun, X,
} from "lucide-react";
import type { Preferences, SettingsProps } from "@xianvault/types";
import { MasterForm } from "./Access";

const sections = [
  { id: "general", label: "常规", icon: SlidersHorizontal },
  { id: "password", label: "主密码", icon: KeyRound },
  { id: "backup", label: "备份与恢复", icon: Archive },
] as const;

export function Settings({
  preferences, onPreferences, onChangePassword, onBackup, onRestore, onClose, vaultName,
}: SettingsProps) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [section, setSection] = useState<(typeof sections)[number]["id"]>("general");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [exported, setExported] = useState(false);

  useEffect(() => {
    const node = dialog.current!;
    node.showModal();
    return () => node.close();
  }, []);

  async function run(action: () => Promise<void | boolean>) {
    setBusy(true);
    setError("");
    setExported(false);
    try {
      if (await action()) setExported(true);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "操作失败，请重试。");
    } finally {
      setBusy(false);
    }
  }

  function update(patch: Partial<Preferences>) {
    void run(() => onPreferences({ ...preferences, ...patch }));
  }

  return (
    <dialog className="dialog settings-dialog" ref={dialog} aria-labelledby="settings-title"
      onCancel={e => { e.preventDefault(); if (!busy) onClose(); }}>
      <div className="settings-layout">
        <nav aria-label="设置选项">
          <h2 id="settings-title">设置</h2>
          {sections.map(({ id, label, icon: Icon }) => (
            <button key={id} className="btn ghost" aria-current={section === id} disabled={busy}
              onClick={() => { setSection(id); setError(""); setExported(false); }}>
              <Icon size={16} />{label}
            </button>
          ))}
        </nav>
        <button type="button" className="icon-btn settings-close" aria-label="关闭设置" title="关闭设置"
          onClick={onClose} disabled={busy}>
          <X size={18} />
        </button>
        <section key={section} aria-labelledby="settings-heading">
          {section === "general" && (
            <>
              <h3 id="settings-heading">外观</h3>
              <div className="settings-theme" role="group" aria-label="主题">
                {(["light", "dark"] as const).map(theme => (
                  <button key={theme} className="btn" aria-pressed={preferences.theme === theme}
                    disabled={busy} onClick={() => update({ theme })}>
                    {theme === "light" ? <Sun size={17} /> : <Moon size={17} />}
                    {theme === "light" ? "浅色" : "深色"}
                  </button>
                ))}
              </div>
              <hr />
              <h3>安全</h3>
              <label className="settings-timer">
                空闲后自动锁定
                <select className="input" value={preferences.idleMinutes} disabled={busy}
                  onChange={e => update({ idleMinutes: Number(e.target.value) })}>
                  {[1, 5, 15, 30, 60].map(n => <option key={n} value={n}>{n} 分钟</option>)}
                </select>
              </label>
              <label className="settings-timer">
                复制后清空剪贴板
                <select className="input" value={preferences.clipboardSeconds} disabled={busy}
                  onChange={e => update({ clipboardSeconds: Number(e.target.value) })}>
                  {[10, 30, 60, 120].map(n => <option key={n} value={n}>{n} 秒</option>)}
                </select>
              </label>
              <p className="access-hint"><Clipboard size={15} />只清除本次复制的内容。系统剪贴板历史记录可能保留副本。</p>
              {error && <p className="error" role="alert">{error}</p>}
            </>
          )}
          {section === "password" && (
            <>
              <h3 id="settings-heading">修改主密码</h3>
              <p>之前的加密备份仍需使用备份时的主密码。</p>
              <MasterForm mode="change" busy={busy} setBusy={setBusy}
                submit={(password, current) => onChangePassword(current, password)} />
            </>
          )}
          {section === "backup" && (
            <>
              <h3 id="settings-heading">加密备份</h3>
              <p>请用新文件名导出「{vaultName}」，已有文件不会被覆盖。</p>
              <button className="btn" disabled={busy} onClick={() => void run(onBackup)}>
                <Download size={16} />导出加密备份
              </button>
              {exported && <p className="settings-success" role="status"><ShieldCheck size={15} />加密备份已保存。</p>}
              {error && <p className="error" role="alert">{error}</p>}
              <hr />
              <h3>恢复到新库</h3>
              <p>验证备份后，应用会切换到新库。原库将保留，锁定后可切换回来。</p>
              <MasterForm mode="restore" busy={busy} setBusy={setBusy}
                submit={password => {
                  setError("");
                  setExported(false);
                  return onRestore(password);
                }} />
            </>
          )}
        </section>
      </div>
    </dialog>
  );
}

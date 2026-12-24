import { useEffect, useRef, useState } from "react";
import {
  Archive, Clipboard, Download, FingerprintPattern, KeyRound, Moon, ShieldCheck, SlidersHorizontal, Sun, X,
} from "lucide-react";
import type { Preferences, SettingsProps } from "@xianvault/types";
import { MasterForm } from "./Access";
import { useTouchId } from "./touchId";

const sections = [
  { id: "general", label: "常规", icon: SlidersHorizontal },
  { id: "password", label: "主密码", icon: KeyRound },
  { id: "touchId", label: "触控 ID", icon: FingerprintPattern },
  { id: "backup", label: "备份与恢复", icon: Archive },
] as const;

export function Settings({
  preferences, onPreferences, onChangePassword, lastBackup, onBackup, onVerifyBackup, onRestore, onClose, touchId,
}: SettingsProps) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [section, setSection] = useState<(typeof sections)[number]["id"]>("general");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const { status, setEnabled } = useTouchId(touchId?.status, busy);
  const enabled = status?.enabled;
  const canToggle = status?.available || enabled;
  // 撤销后保留当前页的成功提示，离开时再隐藏不可用的入口。
  const showTouchId = canToggle || (section === "touchId" && status !== undefined);
  const [confirming, setConfirming] = useState(false);
  const [notice, setNotice] = useState("");
  const toggle = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    const node = dialog.current!;
    node.showModal();
    return () => node.close();
  }, []);

  useEffect(() => {
    if (section !== "touchId") return;
    if (!canToggle) setConfirming(false);
    if (!showTouchId) {
      setSection("general");
      setError("无法读取触控 ID 状态，请稍后重试。");
    }
  }, [section, canToggle, showTouchId]);

  useEffect(() => {
    if (notice && !busy) toggle.current?.focus();
  }, [notice, busy]);

  function cancelConfirmation() {
    setConfirming(false);
    setError("");
    toggle.current?.focus();
  }

  async function changeTouchId(password?: string) {
    if (!touchId) return;
    const activate = password !== undefined;
    const done = activate ? await touchId.enable(password) : await touchId.disable();
    if (!done) throw new Error(activate ? "未开启触控 ID，请重试。" : "未能关闭触控 ID，请重试。");
    setEnabled(activate);
    setConfirming(false);
    setNotice(activate ? "已开启触控 ID。" : "已关闭触控 ID。下次解锁请使用主密码。");
  }

  async function run(action: () => Promise<void>) {
    setBusy(true);
    setError("");
    setNotice("");
    try {
      await action();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "操作失败，请重试。");
    } finally {
      setBusy(false);
    }
  }

  async function exportBackup() {
    const result = await onBackup();
    if (result) setNotice(result.recorded ? "加密备份已保存。" : "加密备份已保存，但未能记录备份时间。");
  }

  function update(patch: Partial<Preferences>) {
    void run(() => onPreferences({ ...preferences, ...patch }));
  }

  return (
    <dialog className="dialog settings-dialog" ref={dialog} aria-labelledby="settings-title"
      onCancel={e => {
        e.preventDefault();
        if (busy) return;
        if (confirming) cancelConfirmation();
        else onClose();
      }}>
      <div className="settings-layout">
        <nav aria-label="设置选项">
          <h2 id="settings-title">设置</h2>
          {sections.filter(({ id }) => id !== "touchId" || showTouchId).map(({ id, label, icon: Icon }) => (
            <button key={id} className="btn ghost" aria-current={section === id} disabled={busy}
              onClick={() => {
                setSection(id);
                setError("");
                setConfirming(false);
                setNotice("");
              }}>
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
                    disabled={busy} onClick={() => { if (preferences.theme !== theme) update({ theme }); }}>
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
              <p>之前的加密备份仍需使用备份时的主密码。{enabled && "修改后，此密码库的触控 ID 将关闭。"}</p>
              <MasterForm mode="change" busy={busy} setBusy={setBusy}
                success={enabled ? "主密码已修改。触控 ID 已关闭，如需使用请重新开启。" : undefined}
                submit={async (password, current) => {
                  await onChangePassword(current, password);
                  if (enabled) setEnabled(false);
                }} />
            </>
          )}
          {section === "touchId" && status && (
            <>
              <h3 id="settings-heading">触控 ID</h3>
              <p id="touch-id-scope">
                此设置仅对这台 Mac 上的当前密码库生效。
                {!status.available && (enabled
                  ? "触控 ID 暂时不可用，仍可撤销本机授权。"
                  : "触控 ID 暂时不可用，恢复后可重新开启。")}
              </p>
              <button type="button" className="touch-id-switch" role="switch" ref={toggle}
                aria-label="使用触控 ID 解锁" aria-describedby="touch-id-scope" aria-checked={enabled}
                disabled={busy || !canToggle} onClick={() => {
                  if (confirming) cancelConfirmation();
                  else { setNotice(""); setConfirming(true); }
                }}>
                <FingerprintPattern size={21} />使用触控 ID 解锁
                <span className="switch-state">{enabled ? "已开启" : "已关闭"}</span>
                <span className="switch-track" aria-hidden="true" />
              </button>
              {notice && <p className="settings-success" role="status"><ShieldCheck size={15} />{notice}</p>}
              {!confirming && status.available && (
                <p className="access-hint"><ShieldCheck size={16} />开启后，当前 Mac 用户录入的所有指纹都能解锁此库。唤起快捷搜索时会自动请求验证。请牢记主密码。</p>
              )}
              {confirming && canToggle && (
                <div className="touch-id-confirm">
                  {enabled ? (
                    <>
                      <h3>关闭触控 ID？</h3>
                      <p>这会撤销此密码库的本机授权。下次解锁时需要输入主密码。</p>
                      {error && <p className="error" role="alert">{error}</p>}
                      <button type="button" className="btn primary" disabled={busy}
                        onClick={() => void run(() => changeTouchId())}>
                        {busy ? "正在关闭…" : "关闭触控 ID"}
                      </button>
                    </>
                  ) : (
                    <>
                      <h3>确认主密码</h3>
                      <p>输入当前密码库的主密码，再按系统提示验证指纹。</p>
                      <MasterForm mode="touchId" busy={busy} setBusy={setBusy} submit={changeTouchId} />
                    </>
                  )}
                  <button type="button" className="btn ghost" disabled={busy} autoFocus={enabled}
                    onClick={cancelConfirmation}>取消</button>
                </div>
              )}
            </>
          )}
          {section === "backup" && (
            <>
              <h3 id="settings-heading">加密备份</h3>
              <p>导出当前密码库的全部条目，包含回收站。已有文件不会被覆盖。</p>
              <div className="backup-export">
                <button className="btn" disabled={busy} onClick={() => void run(exportBackup)}>
                  <Download size={16} />导出加密备份
                </button>
                <span>上次备份<br />
                  {lastBackup == null ? "本机暂无备份记录" : new Date(lastBackup * 1000).toLocaleString("zh-CN")}
                </span>
              </div>
              {notice && <p className="settings-success" role="status"><ShieldCheck size={15} />{notice}</p>}
              {error && <p className="error" role="alert">{error}</p>}
              <hr />
              <h3>验证或恢复备份</h3>
              <p>两种操作都会检查文件和全部条目。只有恢复会创建并打开新库，原库将保留。</p>
              <MasterForm mode="verify" busy={busy} submit={onVerifyBackup} onRestore={onRestore}
                setBusy={pending => {
                  setError("");
                  setNotice("");
                  setBusy(pending);
                }} />
            </>
          )}
        </section>
      </div>
    </dialog>
  );
}

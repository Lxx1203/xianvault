import { useEffect, useId, useLayoutEffect, useState } from "react";
import {
  ArrowLeft, ArrowRight, Eye, EyeOff, FingerprintPattern, FolderOpen, Import, Info, Moon, ShieldCheck, Sun,
} from "lucide-react";
import type { AccessProps, BackupInfo } from "@xianvault/types";
import { Logo } from "@xianvault/ui";
import { usePasswordVisibility } from "./usePasswordVisibility";
import { useTouchId } from "./touchId";
import "./access.css";

function VaultArt() {
  return (
    <svg className="access-art" width="128" height="112" viewBox="0 0 160 140" aria-hidden="true">
      <defs>
        <radialGradient id="xva-shadow">
          <stop stopColor="#092F2E" stopOpacity=".34" />
          <stop offset="1" stopColor="#092F2E" stopOpacity="0" />
        </radialGradient>
        <linearGradient id="xva-side" x2="0" y2="1">
          <stop stopColor="#478F87" />
          <stop offset=".15" stopColor="#246D66" />
          <stop offset="1" stopColor="#12413F" />
        </linearGradient>
        <linearGradient id="xva-shell" x2=".35" y2="1">
          <stop stopColor="#A4E2CC" />
          <stop offset=".3" stopColor="#72C4AF" />
          <stop offset="1" stopColor="#429687" />
        </linearGradient>
        <linearGradient id="xva-door" x2=".65" y2="1">
          <stop stopColor="#86CFB8" />
          <stop offset="1" stopColor="#429889" />
        </linearGradient>
        <linearGradient id="xva-metal" x2=".55" y2="1">
          <stop stopColor="#FFF" />
          <stop offset=".44" stopColor="#DEEDE8" />
          <stop offset=".52" stopColor="#A5C7C3" />
          <stop offset="1" stopColor="#ECF6F2" />
        </linearGradient>
      </defs>
      <ellipse cx="80" cy="124" rx="77" ry="15" fill="url(#xva-shadow)" />
      <g transform="translate(14 17) skewY(3)">
        <path d="M11 96h16v7q0 3-3 3H14q-3 0-3-3Zm72 0h17v7q0 3-3 3H86q-3 0-3-3Z" fill="#173F3D" />
        <path d="M4 4 22-7q5-4 11-4h82q14 0 14 14v73q0 9-7 13l-17 10-20 1H14Q0 100 0 86V14Q0 8 4 4Z" fill="url(#xva-side)" />
        <path d="M4 4 22-7q5-4 11-4h82q7 0 11 5L107 5 97 10H4Z" fill="#BAEDDB" />
        <rect width="111" height="100" rx="14" fill="url(#xva-shell)" stroke="#DDFFF1" strokeOpacity=".36" />
        <rect x="8" y="9" width="95" height="84" rx="10" fill="#B1F5DD" fillOpacity=".55" />
        <rect x="8" y="8" width="95" height="84" rx="10" fill="#195C56" />
        <rect x="11" y="11" width="89" height="78" rx="7" fill="url(#xva-door)" stroke="#B2EBD6" strokeOpacity=".6" />
        {[20, 63].map(y => (
          <g key={y} transform={`translate(96 ${y})`}>
            <rect y="2" width="9" height="18" rx="3" fill="#236F66" />
            <rect width="9" height="18" rx="3" fill="url(#xva-metal)" />
            <path d="M0 9h9" stroke="#588C85" />
          </g>
        ))}
        <rect x="19" y="36" width="9" height="32" rx="4.5" fill="#235F5B" />
        <rect x="17" y="34" width="9" height="32" rx="4.5" fill="url(#xva-metal)" />
        <g transform="translate(59 50)">
          <circle cy="3" r="27" fill="#174D47" fillOpacity=".6" />
          <circle r="27" fill="url(#xva-metal)" />
          <circle r="23.5" fill="#193F3E" />
          <circle r="20" fill="none" stroke="#CDEAE2" strokeWidth="3.5" strokeDasharray="1.22 4.016" transform="rotate(-2)" />
          <path d="M-3-25h6l-3 5Z" fill="#F6BD73" />
          <circle cy="1.5" r="15" fill="#0B2F2C" />
          <circle r="15" fill="url(#xva-metal)" />
          <circle r="11.5" fill="#C1DCD6" stroke="#F1FCF7" />
          <path d="m4-6 3-4" stroke="#30665F" strokeWidth="2.5" strokeLinecap="round" />
        </g>
      </g>
    </svg>
  );
}

function PasswordField({ label, name, placeholder, autoFocus }: {
  label: string;
  name: string;
  placeholder: string;
  autoFocus?: boolean;
}) {
  const [visible, setVisible] = usePasswordVisibility();
  const id = useId();
  const hint = (visible ? "隐藏" : "显示") + label;
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      <div className="master-input" onBlur={e => {
        if (!e.currentTarget.contains(e.relatedTarget)) setVisible(false);
      }}>
        <input
          id={id} className="input" name={name} type={visible ? "text" : "password"}
          placeholder={placeholder} autoFocus={autoFocus} autoComplete="off"
          autoCapitalize="none" autoCorrect="off" spellCheck={false} required
        />
        <button type="button" className="icon-btn" title={hint} aria-label={hint}
          onMouseDown={e => e.preventDefault()}
          onClick={e => {
            if (e.detail > 0) document.getElementById(id)?.focus();
            setVisible(!visible);
          }}>
          {visible ? <EyeOff size={17} /> : <Eye size={17} />}
        </button>
      </div>
    </div>
  );
}

const submitLabels = {
  create: "创建并解锁",
  unlock: "解锁密码库",
  verify: "仅验证备份",
  change: "修改主密码",
  touchId: "开启触控 ID",
};

export function MasterForm({ mode, busy, setBusy, submit, onRestore, touchId, quick, success }: {
  mode: keyof typeof submitLabels;
  busy: boolean;
  setBusy: (pending: boolean) => void;
  submit: (password: string, current: string) => Promise<void | boolean | BackupInfo>;
  onRestore?: AccessProps["onRestore"];
  touchId?: { pending: boolean; unlock: () => void };
  quick?: boolean;
  success?: string;
}) {
  const setting = mode === "create" || mode === "change";
  const [error, setError] = useState("");
  const [changed, setChanged] = useState("");
  const [attempt, setAttempt] = useState(0);
  const [backupAction, setBackupAction] = useState<"verify" | "restore">();
  useLayoutEffect(() => { setError(""); }, [quick]);
  useLayoutEffect(() => {
    // 设置里开始导出时，清除上一次验证的结果。
    if (mode === "verify" && busy && !backupAction) {
      setChanged("");
      setError("");
    }
  }, [mode, busy, backupAction]);

  async function handleSubmit(form: HTMLFormElement, restore?: AccessProps["onRestore"]) {
    if (busy) return;
    setChanged("");
    const data = new FormData(form);
    const password = String(data.get("password") ?? "");
    const current = String(data.get("current") ?? "");
    if (mode === "touchId") form.reset();
    if (mode === "change" && !current) return setError("请输入当前主密码。");
    if (!password) return setError("请输入主密码。");
    if (setting && Array.from(password).length < 10) return setError("主密码至少需要 10 个字符。");
    if (new TextEncoder().encode(password).length > 1024) return setError("主密码不能超过 1024 字节。");
    if (setting && password !== data.get("confirm")) return setError("两次输入的主密码不一致。");

    // 打开系统文件选择器或等待密钥派生前，先清空表单。
    if (mode !== "touchId") form.reset();
    setBusy(true);
    if (mode === "verify") setBackupAction(restore ? "restore" : "verify");
    setError("");
    try {
      const result = await (restore ? restore(password) : submit(password, current));
      if (result && typeof result === "object") {
        setChanged(`备份验证通过。正常条目 ${result.entries} 条，回收站 ${result.trashed} 条。`);
      } else if (mode === "change") setChanged(success ?? "主密码已修改。");
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "操作失败，请重试。");
    } finally {
      setBusy(false);
      setBackupAction(undefined);
      setAttempt(n => n + 1);
    }
  }

  return (
    <form className="master-form" noValidate autoComplete="off"
      onSubmit={event => {
        event.preventDefault();
        void handleSubmit(event.currentTarget);
      }}
      onInput={() => { setError(""); setChanged(""); }}>
      {/* 切入快捷搜索时只清空输入框，保留已经提交的解锁请求及其失败反馈。 */}
      <fieldset key={`${attempt}:${quick}`} disabled={busy}>
        {mode === "change" && (
          <PasswordField name="current" label="当前主密码" placeholder="输入当前主密码" autoFocus />
        )}
        <PasswordField name="password" autoFocus={mode !== "change"}
          label={mode === "change" ? "新主密码" : mode === "verify" ? "备份时的主密码" :
            mode === "touchId" ? "当前主密码" : "主密码"}
          placeholder={setting ? "至少 10 个字符" : "输入主密码"}
        />
        {setting && (
          <PasswordField name="confirm" label={mode === "change" ? "确认新主密码" : "确认主密码"}
            placeholder="再次输入主密码" />
        )}
        {mode === "create" && (
          <p className="access-hint"><Info size={15} />主密码无法找回。仅凭加密备份无法恢复密码库。</p>
        )}
        {error && <p role="alert" className="error">{error}</p>}
        {changed && <p role="status" className="settings-success">{changed}</p>}
        <div className="master-actions">
          <button type="submit" className="btn primary">
            {mode === "verify" && <ShieldCheck size={16} />}
            {mode === "verify" ? (backupAction === "verify" ? "正在验证…" : submitLabels.verify)
              : busy && !touchId?.pending ? "处理中…" : submitLabels[mode]}
            {(mode === "unlock" || mode === "create") && <ArrowRight size={16} />}
          </button>
          {/* 在密码框按回车只验证，恢复必须明确选择。 */}
          {onRestore && (
            <button type="button" className="btn backup-restore"
              onClick={event => void handleSubmit(event.currentTarget.form!, onRestore)}>
              <FolderOpen size={16} />{backupAction === "restore" ? "正在恢复…" : "恢复到新库"}
            </button>
          )}
          {touchId && (
            <button type="button" className="btn touch-id-unlock" onClick={touchId.unlock}
              aria-label="使用触控 ID 解锁" aria-busy={touchId.pending}>
              <FingerprintPattern size={19} />{touchId.pending ? "验证中…" : "触控 ID"}
            </button>
          )}
        </div>
      </fieldset>
    </form>
  );
}

export function Access({
  vaultName, vaults, theme, onTheme, onSwitch, onCreate, onUnlock, onRestore, onVerifyBackup, onCancelQuick, touchId,
}: AccessProps) {
  const [restore, setRestore] = useState(false);
  const [formBusy, setFormBusy] = useState(false);
  const [verifying, setVerifying] = useState(false);
  const [touchError, setTouchError] = useState("");
  const busy = formBusy || verifying;
  const quick = !!onCancelQuick;
  const mode = restore && !quick ? "verify" : vaultName ? "unlock" : "create";
  const themeLabel = theme === "dark" ? "切换到浅色主题" : "切换到深色主题";
  const { status, skipAuto } = useTouchId(mode === "unlock" ? touchId?.status : undefined,
    busy, quick ? unlockTouchId : undefined);
  const canUnlock = status?.available && status.enabled;

  async function unlockTouchId() {
    if (!touchId || busy) return;
    skipAuto();
    setVerifying(true);
    setTouchError("");
    try {
      await touchId.unlock();
    } catch (cause) {
      setTouchError(cause instanceof Error ? cause.message : "触控 ID 验证失败，请重试或输入主密码。");
    } finally {
      setVerifying(false);
    }
  }

  useLayoutEffect(() => {
    if (quick) setRestore(false);
    setTouchError("");
  }, [quick, mode, vaultName]);

  useEffect(() => {
    if (!onCancelQuick || busy) return;
    function cancel(event: KeyboardEvent) {
      if (event.key === "Escape" && !event.isComposing && !event.defaultPrevented) {
        event.preventDefault();
        skipAuto();
        onCancelQuick?.();
      }
    }
    window.addEventListener("keydown", cancel);
    return () => window.removeEventListener("keydown", cancel);
  }, [onCancelQuick, busy, skipAuto]);
  return (
    <div className="access">
      <header>
        <div className="access-brand"><Logo size={29} />XianVault</div>
        <button type="button" className="icon-btn" title={themeLabel} aria-label={themeLabel} disabled={busy}
          onClick={() => onTheme(theme === "dark" ? "light" : "dark")}>
          {theme === "dark" ? <Sun size={18} /> : <Moon size={18} />}
        </button>
      </header>
      <section className="access-body" onInput={() => { skipAuto(); setTouchError(""); }}>
        <VaultArt />
        <h1>{onCancelQuick ? "解锁后打开快捷搜索" : restore ? "验证或恢复备份" : vaultName ? "密码库已锁定" : "创建本地密码库"}</h1>
        {mode === "create" && <p>设置主密码，保护保存在这台设备上的登录信息。</p>}
        {mode === "verify" && <p>两种操作都会检查文件和全部条目。只有恢复会创建并打开新库。{vaultName && "原库将保留。"}</p>}
        {mode === "unlock" && (vaults.length > 1 ? (
          <label className="field">
            密码库
            <select className="input" value={vaultName ?? ""} disabled={busy}
              onChange={e => {
                skipAuto();
                if (!busy && vaults.includes(e.target.value)) onSwitch(e.target.value);
              }}>
              {vaults.map(name => <option key={name} value={name}>{name.replace(/\.sqlite3$/, "") || "密码库"}</option>)}
            </select>
          </label>
        ) : <p>{canUnlock ? "使用触控 ID 或输入主密码解锁。" : "输入主密码以继续访问本地密码库。"}</p>)}
        <MasterForm key={`${mode}:${vaultName}:${verifying}`} mode={mode} busy={busy} quick={quick}
          setBusy={pending => { skipAuto(); setTouchError(""); setFormBusy(pending); }}
          touchId={mode === "unlock" && (canUnlock || verifying) ? { pending: verifying, unlock: unlockTouchId } : undefined}
          submit={mode === "verify" ? onVerifyBackup : vaultName ? onUnlock : onCreate}
          onRestore={mode === "verify" ? onRestore : undefined} />
        {touchError && <p className="error" role="alert">{touchError}</p>}
        <button type="button" className="btn ghost access-secondary" disabled={busy}
          onClick={() => { skipAuto(); if (onCancelQuick) onCancelQuick(); else setRestore(!restore); }}>
          {restore || onCancelQuick ? <ArrowLeft size={16} /> : <Import size={16} />}
          {onCancelQuick ? "取消快捷搜索 (Esc)" : restore ? vaultName ? "返回解锁" : "返回创建密码库" : "从加密备份恢复"}
        </button>
      </section>
    </div>
  );
}

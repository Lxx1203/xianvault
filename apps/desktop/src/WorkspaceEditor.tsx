import { useEffect, useEffectEvent, useLayoutEffect, useRef, useState, type FormEvent } from "react";
import { Eye, EyeOff, KeyRound, RefreshCw, ShieldCheck, Star, WandSparkles, X } from "lucide-react";
import type { Detail, EntryInput, GeneratorOptions, WorkspaceProps } from "@xianvault/types";
import { usePasswordVisibility } from "./usePasswordVisibility";
import "./WorkspaceEditor.css";

interface EditorProps {
  entry: Detail | null;
  defaults: Pick<Detail, "category" | "tags" | "favorite">;
  categories: string[];
  tags: string[];
  onGenerate: WorkspaceProps["onGenerate"];
  onSave: (input: EntryInput) => Promise<void>;
  onClose: () => void;
}

const choices = [
  ["uppercase", "大写字母"],
  ["lowercase", "小写字母"],
  ["digits", "数字"],
  ["symbols", "符号"],
  ["excludeAmbiguous", "排除易混字符"],
] as const;

function Visibility({ visible, toggle, name = "密码" }: { visible: boolean; toggle: () => void; name?: string }) {
  const Icon = visible ? EyeOff : Eye;
  const label = (visible ? "隐藏" : "显示") + name;
  return (
    <button className="icon-btn" type="button" onClick={toggle} aria-label={label} title={label}>
      <Icon size={16} />
    </button>
  );
}

function Generator({ onGenerate, onUse }: Pick<EditorProps, "onGenerate"> & {
  onUse: (value: string) => void;
}) {
  const panel = useRef<HTMLDivElement>(null);
  const [options, setOptions] = useState<GeneratorOptions>({
    length: 20, uppercase: true, lowercase: true, digits: true, symbols: true,
    excludeAmbiguous: false,
  });
  const [visible, setVisible] = usePasswordVisibility();
  const [preview, setPreview] = useState("");
  const [error, setError] = useState("");
  const generate = useEffectEvent(onGenerate);

  useEffect(() => {
    panel.current?.scrollIntoView({ block: "nearest" });
  }, []);
  useEffect(() => {
    let active = true;
    // 滑块停止移动后再请求密码，忽略上一组选项的迟到结果。
    const timer = window.setTimeout(async () => {
      try {
        const password = await generate(options);
        if (active) setPreview(password);
      } catch (reason) {
        if (active) setError(reason instanceof Error ? reason.message : "无法生成密码");
      }
    }, 100);
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [options]);

  function refresh(changes: Partial<GeneratorOptions>) {
    setPreview("");
    setError("");
    setOptions({ ...options, ...changes });
  }

  const { uppercase, lowercase, digits, symbols } = options;
  const singleClass = [uppercase, lowercase, digits, symbols].filter(Boolean).length === 1;
  return (
    <div className="we-generator" role="group" aria-label="密码生成器" ref={panel}>
      <label className="we-length">
        长度
        <input type="range" min="8" max="128" value={options.length}
          onChange={(event) => refresh({ length: event.target.valueAsNumber })} />
        <output>{options.length}</output>
      </label>
      <div className="we-choices">
        {choices.map(([key, label]) => (
          <label key={key}>
            <input type="checkbox" checked={options[key]}
              disabled={key !== "excludeAmbiguous" && options[key] && singleClass}
              onChange={(event) => refresh({ [key]: event.target.checked })} />
            {label}
          </label>
        ))}
      </div>
      <div className="we-row">
        <div className="we-secret">
          <input className="input" aria-label="生成的密码" value={preview}
            type={visible ? "text" : "password"} readOnly />
          <Visibility visible={visible} toggle={() => setVisible(!visible)} />
        </div>
        <button className="icon-btn" type="button" aria-label="重新生成" title="重新生成"
          onClick={() => refresh({})}>
          <RefreshCw size={16} />
        </button>
        <button className="btn primary" type="button" disabled={!preview} onClick={() => onUse(preview)}>
          使用密码
        </button>
      </div>
      {error && <div className="error" role="alert">{error}</div>}
    </div>
  );
}

function DiscardDialog({ onContinue, onDiscard }: { onContinue: () => void; onDiscard: () => void }) {
  const ref = useRef<HTMLDialogElement>(null);
  const keepEditing = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => {
    const dialog = ref.current!;
    dialog.showModal();
    keepEditing.current?.focus();
    return () => dialog.close();
  }, []);

  return (
    <dialog ref={ref} className="dialog we-discard" role="alertdialog"
      aria-labelledby="we-discard-heading" aria-describedby="we-discard-message"
      onCancel={event => {
        event.preventDefault();
        event.stopPropagation();
        onContinue();
      }}>
      <h2 id="we-discard-heading">放弃未保存的更改？</h2>
      <p id="we-discard-message">放弃后，本次编辑的内容将丢失。</p>
      <div className="we-row">
        <button type="button" className="btn" ref={keepEditing} onClick={onContinue}>继续编辑</button>
        <button type="button" className="btn danger" onClick={onDiscard}>放弃更改</button>
      </div>
    </dialog>
  );
}

const textFields = ["title", "username", "url", "password", "category", "notes"] as const;
const splitTags = (text: string) => text.split(/[,，]/).map((tag) => tag.trim()).filter(Boolean);

export function WorkspaceEditor({ entry, defaults, categories, tags, onGenerate, onSave, onClose }: EditorProps) {
  const dialog = useRef<HTMLDialogElement>(null);
  const title = useRef<HTMLInputElement>(null);
  const password = useRef<HTMLInputElement>(null);
  const totpInput = useRef<HTMLInputElement>(null);
  const [totpAction, setTotpAction] = useState<"keep" | "replace" | "remove">("keep");
  const [showKey, setShowKey] = usePasswordVisibility();
  const { hasTotp, ...initial } = entry ?? { hasTotp: false };
  const editingKey = !hasTotp || totpAction === "replace";
  const [original] = useState(() => ({
    title: "", url: "", username: "", notes: "", id: null, ...defaults, ...initial, password: "",
  }));
  const [draft, setDraft] = useState(original);
  const [tagInput, setTagInput] = useState("");
  const [visible, setVisible] = usePasswordVisibility();
  const [generating, setGenerating] = useState(false);
  const [saving, setSaving] = useState(false);
  const [confirmDiscard, setConfirmDiscard] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    const element = dialog.current!;
    element.showModal();
    title.current?.focus();
    return () => element.close();
  }, []);

  function requestClose() {
    if (saving) return;
    const changed = textFields.some(name => draft[name] !== original[name])
      || draft.favorite !== original.favorite
      || draft.tags.length !== original.tags.length
      || draft.tags.some((tag, index) => tag !== original.tags[index])
      || tagInput.trim() || totpInput.current?.value || totpAction === "remove";
    if (!changed) return onClose();
    setVisible(false);
    setShowKey(false);
    setConfirmDiscard(true);
  }

  function field(name: typeof textFields[number]) {
    return {
      id: `we-${name}`,
      value: draft[name],
      onChange: (event: FormEvent<HTMLInputElement | HTMLTextAreaElement>) =>
        setDraft({ ...draft, [name]: event.currentTarget.value }),
    };
  }

  function mergedTags() {
    const names = [...new Set([...draft.tags, ...splitTags(tagInput)])];
    if (names.length > 32 || names.some((name) => [...name].length > 64)) {
      setError("最多添加 32 个标签，每个标签不超过 64 个字符");
      return;
    }
    setError("");
    return names;
  }

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (saving || generating) return;
    if (!draft.title.trim()) {
      setError("请输入标题");
      title.current?.focus();
      return;
    }
    const names = mergedTags();
    if (!names) return;
    const key = totpInput.current?.value.trim();
    if (!key && (totpAction === "replace" || totpInput.current?.value)) {
      setError("请输入动态验证码密钥或 otpauth 链接");
      totpInput.current?.focus();
      return;
    }
    setSaving(true);
    try {
      // 原密钥不回传到编辑器，仅显式移除时才发送空字符串。
      await onSave({
        ...draft, tags: names, password: draft.password || null,
        totp: totpAction === "remove" ? "" : key || null,
      });
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "无法保存登录信息");
      setSaving(false);
    }
  }

  function dismiss() {
    if (confirmDiscard) setConfirmDiscard(false);
    else if (generating) setGenerating(false);
    else requestClose();
  }

  return (
    <dialog className="dialog we-editor" ref={dialog} aria-labelledby="we-heading"
      onKeyDown={event => {
        // 连续按 Esc 时，浏览器可能发出不可取消的 cancel 事件，提前关闭外层编辑器。
        if (event.key !== "Escape" || event.nativeEvent.isComposing || event.keyCode === 229 || event.defaultPrevented) return;
        event.preventDefault();
        if (!event.repeat) dismiss();
      }}
      onCancel={event => { event.preventDefault(); dismiss(); }}>
      <form onSubmit={submit} spellCheck={false} autoComplete="off" autoCapitalize="off" aria-busy={saving}>
        <header>
          <KeyRound size={19} />
          <h2 id="we-heading">{entry ? "编辑登录信息" : "新建登录信息"}</h2>
          <button type="button" className="btn ghost we-star" aria-pressed={draft.favorite} disabled={saving}
            onClick={() => setDraft({ ...draft, favorite: !draft.favorite })}>
            <Star size={16} fill={draft.favorite ? "currentColor" : "none"} />
            {draft.favorite ? "已收藏" : "收藏"}
          </button>
          <button type="button" className="icon-btn" aria-label="关闭" disabled={saving} onClick={requestClose}>
            <X size={18} />
          </button>
        </header>
        <div className="we-fields" inert={saving}>
          <label htmlFor="we-title">标题</label>
          <input className="input" {...field("title")} ref={title} required maxLength={256}
            placeholder="网站或应用名称" />
          <label htmlFor="we-url">网址</label>
          <input className="input" {...field("url")} inputMode="url" maxLength={4096}
            placeholder="https://example.com" />
          <label htmlFor="we-username">用户名</label>
          <input className="input" {...field("username")} maxLength={1024} placeholder="账号或邮箱" />
          <label htmlFor="we-password">密码</label>
          <div>
            <div className="we-row">
              <div className="we-secret">
                <input className="input" {...field("password")} ref={password} required={!entry}
                  type={visible ? "text" : "password"} autoComplete="new-password"
                  placeholder={entry ? "留空保留原密码" : "输入或生成密码"} />
                <Visibility visible={visible} toggle={() => setVisible(!visible)} />
              </div>
              <button type="button" className="btn we-wand" aria-expanded={generating}
                onClick={() => setGenerating(!generating)}>
                <WandSparkles size={16} />
                {generating ? "收起" : "生成密码"}
              </button>
            </div>
            {generating && <Generator onGenerate={onGenerate} onUse={(value) => {
              setDraft({ ...draft, password: value });
              setGenerating(false);
              setVisible(false);
              password.current?.focus();
            }} />}
          </div>
          <label htmlFor={editingKey ? "we-totp" : undefined}>验证码</label>
          {editingKey ? (
            <div>
              <div className="we-row">
                <div className="we-secret">
                  <input id="we-totp" className="input" ref={totpInput} aria-label="动态验证码密钥"
                    aria-describedby="we-totp-hint" type={showKey ? "text" : "password"}
                    autoFocus={totpAction === "replace"} autoComplete="off" autoCorrect="off"
                    placeholder={hasTotp ? "粘贴新密钥或 otpauth:// 链接" : "粘贴 Base32 密钥或 otpauth:// 链接（可选）"} />
                  <Visibility name="密钥" visible={showKey} toggle={() => setShowKey(!showKey)} />
                </div>
                {hasTotp && (
                  <button className="btn" type="button" onClick={() => {
                    setShowKey(false);
                    setTotpAction("keep");
                    setError("");
                  }}>取消更换</button>
                )}
              </div>
              <p className="we-totp-hint" id="we-totp-hint">
                TOTP 默认 6 位，每 30 秒更新。{!hasTotp && "添加后，不支持 TOTP 的旧版将无法打开此库。"}
              </p>
            </div>
          ) : totpAction === "remove" ? (
            <div className="we-row we-totp">
              <span role="status" className="error">保存后将移除密钥，请先确认有其他登录方式。</span>
              <button className="btn" type="button" onClick={() => setTotpAction("keep")}>撤销移除</button>
            </div>
          ) : (
            <div className="we-row we-totp">
              <span><ShieldCheck size={16} />已设置 TOTP</span>
              <button className="btn" type="button" onClick={() => setTotpAction("replace")}>更换密钥</button>
              <button className="btn ghost" type="button" aria-label="移除动态验证码"
                onClick={() => setTotpAction("remove")}>移除</button>
            </div>
          )}
          <label htmlFor="we-category">分类</label>
          <div>
            <input className="input" {...field("category")} maxLength={128}
              placeholder="选择或输入分类" list="we-categories" />
            <datalist id="we-categories">
              {categories.map((name) => <option key={name} value={name} />)}
            </datalist>
          </div>
          <label htmlFor="we-tags">标签</label>
          <div className="input we-tags">
            {draft.tags.map((tag) => (
              <button key={tag} type="button" aria-label={`移除标签 ${tag}`}
                onClick={() => setDraft({ ...draft, tags: draft.tags.filter((name) => name !== tag) })}>
                <span>{tag}</span><X size={13} />
              </button>
            ))}
            <input id="we-tags" list="we-suggestions" value={tagInput}
              placeholder="用逗号分隔，回车添加"
              onChange={(event) => setTagInput(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Enter" && !event.nativeEvent.isComposing) {
                  event.preventDefault();
                  const names = mergedTags();
                  if (!names) return;
                  setDraft({ ...draft, tags: names });
                  setTagInput("");
                }
              }} />
            <datalist id="we-suggestions">
              {tags.filter((tag) => !draft.tags.includes(tag)).map((tag) => <option key={tag} value={tag} />)}
            </datalist>
          </div>
          <label htmlFor="we-notes">备注</label>
          <textarea className="input" {...field("notes")} rows={2} maxLength={16384}
            placeholder="添加备注（可选）" />
        </div>
        <footer>
          {error && <div className="error" role="alert">{error}</div>}
          <button type="button" className="btn" onClick={requestClose} disabled={saving}>取消</button>
          <button className="btn primary" disabled={saving || generating}>
            {saving ? "保存中…" : "保存"}
          </button>
        </footer>
      </form>
      {confirmDiscard && (
        <DiscardDialog onContinue={() => setConfirmDiscard(false)} onDiscard={onClose} />
      )}
    </dialog>
  );
}

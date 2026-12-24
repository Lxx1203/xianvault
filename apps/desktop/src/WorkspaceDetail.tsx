import { useEffect, useEffectEvent, useRef, useState } from "react";
import {
  Copy, Eye, EyeOff, Folder, KeyRound, Pencil, Star, Trash2,
} from "lucide-react";
import type { CopyField, Detail, WorkspaceProps } from "@xianvault/types";
import { TotpField } from "./TotpField";

// 直接用标题生成图标，避免向第三方图标服务透露站点。
export function Avatar({ title }: { title: string }) {
  const initial = String.fromCodePoint(title.codePointAt(0) ?? 0x3f).toUpperCase();
  const tone = (initial.codePointAt(0) ?? 0) % 6;
  return <span aria-hidden="true" className={`ws-avatar ws-avatar-${tone}`}>{initial}</span>;
}

interface DetailProps extends Pick<WorkspaceProps, "onDetail" | "onReveal" | "onTotp" | "recordsReadOnly"> {
  id: string;
  modifier: string;
  modal: boolean;
  deleting: boolean;
  setDeleting: (value: boolean) => void;
  onCopy: (field: CopyField) => void;
  onEdit: (entry: Detail) => void;
  onFavorite: (entry: Detail) => Promise<void>;
  onDelete: () => Promise<void>;
  onError: (error: unknown) => void;
}

export function WorkspaceDetail({
  id, onDetail, recordsReadOnly, modifier, onEdit, modal, deleting, setDeleting,
  onCopy, onFavorite, onDelete, onReveal, onTotp, onError,
}: DetailProps) {
  const [detail, setDetail] = useState<Detail | null>(null);
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const [password, setPassword] = useState<string | null>(null);
  const [pending, setPending] = useState(false);
  const request = useRef(0);
  const load = useEffectEvent(() => onDetail(id));

  useEffect(() => {
    let ignore = false;
    load().then((entry) => {
      if (!ignore) setDetail(entry);
    }).catch((reason) => {
      if (!ignore) setError(reason instanceof Error ? reason.message : "读取条目失败");
    });
    return () => { ignore = true; };
  }, [id]);

  function hide() {
    request.current += 1;
    setPending(false);
    setPassword(null);
  }

  useEffect(() => {
    if (modal) hide();
    const escape = (event: KeyboardEvent) => {
      if (event.key === "Escape") hide();
    };
    window.addEventListener("blur", hide);
    window.addEventListener("keydown", escape);
    document.addEventListener("visibilitychange", hide);
    return () => {
      // 切换条目、窗口失焦或锁定后，丢弃尚未返回的明文。
      request.current += 1;
      window.removeEventListener("blur", hide);
      window.removeEventListener("keydown", escape);
      document.removeEventListener("visibilitychange", hide);
    };
  }, [modal]);

  useEffect(() => {
    if (password === null) return;
    const timer = setTimeout(hide, 30_000);
    return () => clearTimeout(timer);
  }, [password]);

  async function togglePassword() {
    if (password !== null || pending) return hide();
    const token = ++request.current;
    setPending(true);
    try {
      const value = await onReveal(id);
      if (request.current === token) setPassword(value);
    } catch (error) {
      if (request.current === token) onError(error);
    } finally {
      if (request.current === token) setPending(false);
    }
  }

  async function toggleFavorite(entry: Detail) {
    setSaving(true);
    try {
      await onFavorite(entry);
    } catch (error) {
      onError(error);
    } finally {
      setSaving(false);
    }
  }

  if (!detail) return <section className="ws-empty">{error && <p role="alert">{error}</p>}</section>;
  const favoriteLabel = detail.favorite ? "取消收藏" : "添加收藏";
  const eyeLabel = password !== null || pending ? "隐藏密码" : "显示密码";

  return (
    <section className="ws-detail" aria-label="条目详情">
      <header className="ws-detail-actions">
        <span><KeyRound size={15} />登录信息</span>
        <button className="icon-btn" aria-label={favoriteLabel} title={favoriteLabel}
          disabled={recordsReadOnly || saving} onClick={() => toggleFavorite(detail)}>
          <Star size={18} className={detail.favorite ? "ws-star" : undefined}
            fill={detail.favorite ? "currentColor" : "none"} />
        </button>
        <button className="btn ghost" disabled={recordsReadOnly || saving} onClick={() => onEdit(detail)}>
          <Pencil size={15} />编辑
        </button>
        <button className="icon-btn ws-remove" aria-label="删除条目" title="移入回收站"
          disabled={recordsReadOnly || saving} onClick={() => setDeleting(true)}>
          <Trash2 size={17} />
        </button>
      </header>
      <div className="ws-detail-scroll">
        <div className="ws-hero">
          <Avatar title={detail.title} />
          <div>
            <h2>{detail.title}</h2>
            <p><Folder size={13} />{detail.category || "未分类"}</p>
          </div>
        </div>
        <dl className="ws-credentials">
          <div>
            <dt>用户名</dt>
            <dd dir="auto">{detail.username || "未填写"}</dd>
            <dd className="ws-actions">
              {detail.username && (
                <button className="icon-btn" aria-label="复制用户名" title="复制用户名" onClick={() => onCopy("username")}>
                  <Copy size={16} />
                </button>
              )}
            </dd>
          </div>
          <div>
            <dt>密码</dt>
            <dd className={password !== null ? "ws-secret" : "ws-mask"}>{password ?? "••••••••••••"}</dd>
            <dd className="ws-actions">
              <button className="icon-btn" aria-label={eyeLabel} title={eyeLabel} onClick={togglePassword}>
                {password !== null || pending ? <EyeOff size={17} /> : <Eye size={17} />}
              </button>
              <button className="icon-btn" aria-label="复制密码" title={`复制密码 (${modifier} C)`}
                onClick={() => onCopy("password")}>
                <Copy size={16} />
              </button>
            </dd>
          </div>
          {detail.hasTotp && (
            <TotpField id={id} modal={modal} onTotp={onTotp} onCopy={() => onCopy("totp")} />
          )}
          {detail.url && (
            <div>
              <dt>网址</dt>
              <dd>{detail.url}</dd>
            </div>
          )}
        </dl>
        {detail.tags.length > 0 && (
          <div className="ws-meta">
            <h3>标签</h3>
            <div className="ws-tags">
              {detail.tags.map((tag) => <span key={tag}>{tag}</span>)}
            </div>
          </div>
        )}
        {detail.notes && (
          <div className="ws-meta">
            <h3>备注</h3>
            <p>{detail.notes}</p>
          </div>
        )}
      </div>
      <footer className="ws-shortcuts">
        <span><kbd>↑</kbd><kbd>↓</kbd>切换条目</span>
        <span><kbd>{modifier} C</kbd>复制密码</span>
      </footer>
      {deleting && (
        <DeleteDialog title={detail.title} username={detail.username} url={detail.url}
          onClose={() => setDeleting(false)} onDelete={onDelete} />
      )}
    </section>
  );
}

export function DeleteDialog({ title, username, url, permanent = false, onClose, onDelete }: {
  title: string;
  username: string;
  url: string;
  permanent?: boolean;
  onClose: () => void;
  onDelete: () => Promise<void>;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    const dialog = ref.current!;
    dialog.showModal();
    return () => dialog.close();
  }, []);

  async function confirm() {
    setBusy(true);
    try {
      await onDelete();
    } catch (error) {
      setError(error instanceof Error ? error.message : "删除失败，请重试");
      setBusy(false);
    }
  }

  return (
    <dialog className="dialog ws-delete" aria-labelledby="ws-delete-title" aria-describedby="ws-delete-warning" ref={ref}
      onCancel={(event) => { event.preventDefault(); event.stopPropagation(); if (!busy) onClose(); }}>
      <h2 id="ws-delete-title">{permanent ? "彻底删除这条登录信息？" : "移入回收站？"}</h2>
      <p id="ws-delete-warning">{permanent
        ? "将从当前密码库永久删除，无法撤销。之前的备份不受影响。"
        : "移入后不再出现在搜索结果中，可在回收站恢复。含回收站条目的库和备份需要新版应用才能打开。"}</p>
      <dl tabIndex={0}>
        <dt>标题</dt><dd dir="auto">{title}</dd>
        <dt>用户名</dt><dd dir="auto">{username || "未填写"}</dd>
        <dt>网址</dt><dd dir="auto">{url || "未填写"}</dd>
      </dl>
      {error && <p className="error" role="alert">{error}</p>}
      <div>
        <button className="btn" disabled={busy} onClick={onClose}>取消</button>
        <button className={permanent ? "btn danger" : "btn primary"} disabled={busy} onClick={confirm}>
          {permanent ? "确认彻底删除" : "移入回收站"}
        </button>
      </div>
    </dialog>
  );
}

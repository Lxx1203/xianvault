import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { ArrowDown, ArrowUp, KeyRound, Search, SearchX, Star, User, X } from "lucide-react";
import { Logo } from "@xianvault/ui";
import { useActivity } from "./useActivity";
import { Avatar } from "./WorkspaceDetail";
import { quickClient, type Field, type Hit } from "./quick";
import "./workspace.css";
import "./quick.css";

export function QuickSearch() {
  const [api] = useState(quickClient);
  const [query, setQuery] = useState("");
  const [items, setItems] = useState<Hit[]>();
  const [index, setIndex] = useState(0);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const row = useRef<HTMLButtonElement>(null);
  const selected = items?.[index];

  useEffect(() => {
    document.title = "XianVault · 快捷搜索";
    function focus() { input.current?.focus(); }
    function dismiss(event: globalThis.KeyboardEvent) {
      if (event.key === "Escape" && !event.isComposing && event.keyCode !== 229) {
        event.preventDefault();
        void api.close().catch(report);
      }
    }
    focus();
    window.addEventListener("focus", focus);
    window.addEventListener("keydown", dismiss);
    return () => {
      window.removeEventListener("focus", focus);
      window.removeEventListener("keydown", dismiss);
    };
  }, [api]);

  useActivity(true, api.activity);

  useEffect(() => {
    let active = true;
    void api.search(query).then(result => {
      if (!active || !result) return;
      document.documentElement.dataset.theme = result.theme;
      setItems(result.entries);
    }).catch(error => {
      if (active) report(error);
    });
    return () => { active = false; };
  }, [api, query]);

  useEffect(() => {
    row.current?.scrollIntoView({ block: "nearest" });
  }, [selected]);

  function report(reason: unknown) {
    setError(reason instanceof Error ? reason.message : "操作失败，请重试");
  }

  function search(value: string) {
    if (query === value) return;
    // 输入变化时立即撤下上一批选项，避免快速按回车复制到旧账号。
    setItems(undefined);
    setQuery(value);
    setIndex(0);
    setError("");
  }

  async function copy(field: Field, item = selected) {
    if (busy || !item || (field === "username" && !item.username)) return;
    setBusy(true);
    setError("");
    try {
      await api.copy(item.id, field);
    } catch (reason) {
      setBusy(false);
      report(reason);
      input.current?.focus();
    }
  }

  function onKey(event: KeyboardEvent<HTMLInputElement>) {
    if (busy || event.nativeEvent.isComposing || event.keyCode === 229 ||
        event.metaKey || event.ctrlKey || event.altKey || !items?.length) return;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      const step = event.key === "ArrowDown" ? 1 : -1;
      setIndex(i => Math.min(items.length - 1, Math.max(0, i + step)));
      setError("");
    } else if (event.key === "Enter") {
      if (!event.repeat) void copy(event.shiftKey ? "username" : "password");
    } else {
      return;
    }
    event.preventDefault();
  }

  return (
    <main className="quick" aria-label="快捷搜索">
      <header>
        <Logo size={27} />
        <input ref={input} autoFocus role="combobox" aria-label="搜索登录信息" aria-expanded="true"
          aria-autocomplete="list" aria-controls="quick-results" aria-activedescendant={selected && `hit-${index}`}
          placeholder="搜索网站、账号或标签" autoComplete="off" autoCorrect="off" autoCapitalize="off"
          spellCheck={false} value={query} readOnly={busy} onKeyDown={onKey}
          onChange={event => search(event.target.value)} />
        {query && <button className="icon-btn" aria-label="清空搜索" disabled={busy}
          onClick={() => { search(""); input.current?.focus(); }}><X size={16} /></button>}
        <button className="quick-close" title="关闭快捷搜索" aria-label="关闭快捷搜索"
          onClick={() => void api.close().catch(report)}><kbd>Esc</kbd></button>
      </header>
      <div className="quick-caption" role="status">
        <Search size={14} />
        {error ? <span className="error" role="alert">{error}</span>
          : busy ? "正在复制…" : !items ? "正在搜索…" : query ? `找到 ${items.length} 条登录信息` : `全部登录信息 · ${items.length}`}
      </div>
      <div className="quick-rows" role="listbox" aria-label="匹配的登录信息" id="quick-results">
        {items?.map((item, i) => (
          <button key={item.id} id={`hit-${i}`} type="button" role="option" aria-selected={i === index}
            ref={i === index ? row : null} tabIndex={-1} disabled={busy}
            onMouseDown={event => event.preventDefault()}
            onClick={() => { setIndex(i); setError(""); input.current?.focus(); }}
            onDoubleClick={() => void copy("password", item)}>
            <Avatar title={item.title} />
            <span className="ws-row-name">
              <strong className="ws-ellipsis" title={item.title} dir="auto">{item.title}</strong>
              <span className="ws-ellipsis" title={item.username} dir="auto">{item.username || "未填写用户名"}</span>
            </span>
            {item.favorite && <Star className="ws-star" size={14} fill="currentColor" aria-label="已收藏" />}
            {item.url && <span className="quick-url ws-ellipsis" title={item.url} dir="auto">{item.url}</span>}
          </button>
        ))}
        {items?.length === 0 && <div className="quick-empty">
          <SearchX size={33} />
          <strong>{query ? "没有匹配的登录信息" : "暂无登录信息"}</strong>
          {query ? "试试其他网站、账号或标签" : "请在主窗口中添加账号"}
        </div>}
      </div>
      <footer>
        <span><kbd><ArrowUp size={12} /></kbd><kbd><ArrowDown size={12} /></kbd> 选择</span>
        <button className="btn ghost" disabled={busy || !selected?.username} onClick={() => void copy("username")}>
          <User size={15} />复制用户名 <kbd>Shift ↵</kbd>
        </button>
        <button className="btn primary" disabled={busy || !selected} onClick={() => void copy("password")}>
          <KeyRound size={15} />复制密码 <kbd>↵</kbd>
        </button>
      </footer>
    </main>
  );
}

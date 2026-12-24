import { useEffect, useEffectEvent, useMemo, useRef, useState } from "react";
import {
  Folder, FolderOpen, Hash, KeyRound, LockKeyhole, Plus, Search, SearchX,
  ScanSearch, Settings, Star, Trash2, X,
} from "lucide-react";
import { Logo } from "@xianvault/ui";
import type { CopyField, Detail, EntryInput, Summary, WorkspaceProps } from "@xianvault/types";
import { ThemeToggle } from "./ThemeToggle";
import { Avatar, WorkspaceDetail } from "./WorkspaceDetail";
import { WorkspaceEditor } from "./WorkspaceEditor";
import { TrashDialog } from "./TrashDialog";
import "./workspace.css";

type Filter =
  | { kind: "all" | "favorites" }
  | { kind: "category" | "tag"; value: string };

type Notice = { text: string; error?: boolean };

const modifier = /Mac/.test(navigator.platform) ? "⌘" : "Ctrl";

function filterTitle(filter: Filter) {
  switch (filter.kind) {
    case "all": return "全部条目";
    case "favorites": return "我的收藏";
    case "category": return filter.value || "未分类";
    case "tag": return `# ${filter.value}`;
  }
}

function includes(filter: Filter, entry: Pick<Summary, "category" | "favorite" | "tags">) {
  switch (filter.kind) {
    case "all": return true;
    case "favorites": return entry.favorite;
    case "category": return entry.category === filter.value;
    case "tag": return entry.tags.includes(filter.value);
  }
}

function counts(values: string[]) {
  const count = new Map<string, number>();
  for (const value of values) count.set(value, (count.get(value) ?? 0) + 1);
  return [...count].sort(([a], [b]) => a.localeCompare(b, "zh-CN"));
}

export function Workspace({
  entries, matches, query, onQuery, onDetail, onReveal, onTotp, onCopy, onGenerate, onSave,
  onDelete, onSettings, onLock, onQuick, shortcut, settingsOpen, theme, onTheme, themePending,
  trashCount, onListTrash, onRestoreEntry, onPurge, recordsReadOnly,
}: WorkspaceProps) {
  const [filter, setFilter] = useState<Filter>({ kind: "all" });
  const [selected, setSelected] = useState<string | null>(null);
  const [editor, setEditor] = useState<Detail | null | undefined>();
  const [deletingId, setDeletingId] = useState<string | null>(null);
  const [trashOpen, setTrashOpen] = useState(false);
  const [notice, setNotice] = useState<Notice | null>(null);
  const [version, setVersion] = useState(0);
  const search = useRef<HTMLInputElement>(null);
  const activeRow = useRef<HTMLButtonElement>(null);
  const modal = editor !== undefined || deletingId !== null || settingsOpen || trashOpen;

  const { categories, tags, favorites } = useMemo(() => ({
    categories: counts(entries.map((entry) => entry.category)),
    tags: counts(entries.flatMap((entry) => entry.tags)),
    favorites: entries.filter((entry) => entry.favorite).length,
  }), [entries]);
  const items = matches.filter((entry) => includes(filter, entry));
  const index = Math.max(0, items.findIndex((entry) => entry.id === selected));
  const activeId = items[index]?.id;

  useEffect(() => {
    activeRow.current?.scrollIntoView({ block: "nearest" });
  }, [activeId, index]);

  useEffect(() => {
    if (!notice) return;
    const timer = setTimeout(() => setNotice(null), notice.error ? 5000 : 2200);
    return () => clearTimeout(timer);
  }, [notice]);

  // 删除或修改最后一个条目后，原来的分类、标签可能已经不存在。
  useEffect(() => {
    if ("value" in filter && !entries.some((entry) => includes(filter, entry))) {
      setFilter({ kind: "all" });
    }
  }, [entries, filter]);

  function choose(next: Filter) {
    setFilter(next);
    setSelected(null);
    if (query) onQuery("");
  }

  function report(error: unknown) {
    setNotice({ text: error instanceof Error ? error.message : "操作失败，请重试", error: true });
  }

  async function copy(field: CopyField) {
    if (!activeId) return;
    try {
      await onCopy(activeId, field);
      const labels = { password: "密码", username: "用户名", totp: "动态验证码" };
      setNotice({ text: `已复制${labels[field]}` });
    } catch (error) {
      report(error);
    }
  }

  async function save(input: EntryInput) {
    const id = await onSave(input);
    if (!includes(filter, input)) setFilter({ kind: "all" });
    if (query) onQuery("");
    setSelected(id);
    setVersion((value) => value + 1);
    setEditor(undefined);
    setNotice({ text: "条目已保存" });
  }

  const onKey = useEffectEvent((event: KeyboardEvent) => {
    if (event.isComposing || event.keyCode === 229 || event.defaultPrevented || event.altKey) return;
    const command = event.ctrlKey || event.metaKey;
    const key = event.key.toLowerCase();
    // 弹窗内仅保留锁定快捷键，其他按键交给当前表单。
    if (command && key === "l") {
      event.preventDefault();
      onLock();
      return;
    }
    if (modal) return;
    const inSearch = document.activeElement === search.current;
    if (command && (key === "k" || key === "f")) {
      search.current?.focus();
      search.current?.select();
    } else if (command && key === "n" && !recordsReadOnly) {
      setEditor(null);
    } else if (command && key === "c" && activeId) {
      // 用户已选中文本时保留系统的原生复制行为。
      if (window.getSelection()?.toString() ||
          (inSearch && search.current?.selectionStart !== search.current?.selectionEnd)) return;
      if (!event.repeat) void copy("password");
    } else if (!command && key === "escape" && query) {
      onQuery("");
    } else if (!command && key === "enter" && inSearch && activeId) {
      activeRow.current?.focus();
    } else if (!command && (key === "arrowdown" || key === "arrowup") && activeId) {
      const next = Math.max(0, Math.min(items.length - 1, index + (key === "arrowdown" ? 1 : -1)));
      setSelected(items[next].id);
      const nextRow = activeRow.current?.parentElement?.children[next];
      if (!inSearch && nextRow instanceof HTMLElement) nextRow.focus();
    } else {
      return;
    }
    event.preventDefault();
  });

  useEffect(() => {
    function handleKey(event: KeyboardEvent) { onKey(event); }
    window.addEventListener("keydown", handleKey);
    return () => window.removeEventListener("keydown", handleKey);
  }, []);

  return (
    <main className="ws">
      <aside className="ws-rail">
        <div className="ws-brand">
          <Logo size={34} />
          <strong>XianVault</strong>
        </div>
        <nav className="ws-nav" aria-label="浏览密码库">
          <button aria-current={filter.kind === "all"} onClick={() => choose({ kind: "all" })}>
            <KeyRound size={17} />全部条目<span>{entries.length}</span>
          </button>
          <button aria-current={filter.kind === "favorites"} onClick={() => choose({ kind: "favorites" })}>
            <Star size={17} />我的收藏<span>{favorites}</span>
          </button>
          <button aria-haspopup="dialog" aria-label="回收站" onClick={() => setTrashOpen(true)}>
            <Trash2 size={17} />回收站<span>{trashCount}</span>
          </button>
          {categories.length > 0 && <h2>分类</h2>}
          {categories.map(([name, count]) => (
            <button key={name} aria-current={filter.kind === "category" && filter.value === name}
              onClick={() => choose({ kind: "category", value: name })}>
              {name ? <Folder size={16} /> : <FolderOpen size={16} />}
              <span className="ws-ellipsis" title={name}>{name || "未分类"}</span>
              <span>{count}</span>
            </button>
          ))}
          {tags.length > 0 && <h2>标签</h2>}
          {tags.map(([name, count]) => (
            <button key={name} aria-current={filter.kind === "tag" && filter.value === name}
              onClick={() => choose({ kind: "tag", value: name })}>
              <Hash size={16} />
              <span className="ws-ellipsis" title={name}>{name}</span>
              <span>{count}</span>
            </button>
          ))}
        </nav>
        <button className="btn ghost ws-quick" disabled={recordsReadOnly} onClick={onQuick}
          title={shortcut ? `快捷搜索 (${shortcut})` : "全局快捷键不可用，点击打开快捷搜索"}>
          <ScanSearch size={16} />快捷搜索{shortcut && <kbd>{shortcut}</kbd>}
        </button>
        <div className="ws-tools">
          <button className="btn ghost" onClick={onSettings} disabled={themePending}>
            <Settings size={16} />设置
          </button>
          <ThemeToggle theme={theme} onTheme={onTheme} disabled={themePending} />
          <button className="btn ghost" title={`锁定 (${modifier} L)`} onClick={onLock}>
            <LockKeyhole size={16} />锁定
          </button>
        </div>
      </aside>
      <section className="ws-list" aria-label="条目列表">
        <div className="ws-list-top">
          <div className="ws-list-title">
            <h1 className="ws-ellipsis" title={filterTitle(filter)}>{filterTitle(filter)}</h1>
            <button className="btn primary" title={`新建条目 (${modifier} N)`} disabled={recordsReadOnly} onClick={() => setEditor(null)}>
              <Plus size={16} />新建
            </button>
          </div>
          <div className="ws-search">
            <Search size={16} />
            <input ref={search} type="text" aria-label="搜索条目" placeholder="搜索条目"
              value={query} onChange={(event) => { onQuery(event.target.value); setSelected(null); }}
              autoCapitalize="off" autoComplete="off" spellCheck={false} />
            {query ? (
              <button className="icon-btn" aria-label="清空搜索" onClick={() => { onQuery(""); search.current?.focus(); }}>
                <X size={15} />
              </button>
            ) : <kbd>{modifier} K</kbd>}
          </div>
        </div>
        <div className="ws-rows" role="listbox" aria-label="搜索结果">
          {items.map((item) => (
            <button key={item.id} role="option" aria-selected={item.id === activeId}
              ref={item.id === activeId ? activeRow : null} tabIndex={item.id === activeId ? 0 : -1}
              onClick={() => setSelected(item.id)}>
              <Avatar title={item.title} />
              <span className="ws-row-name">
                <strong className="ws-ellipsis">{item.title}</strong>
                <span className="ws-ellipsis">{item.username || item.url || "未填写用户名"}</span>
              </span>
              {item.favorite && <Star className="ws-star" size={14} fill="currentColor" aria-label="已收藏" />}
            </button>
          ))}
        </div>
      </section>
      {activeId ? (
        <WorkspaceDetail recordsReadOnly={recordsReadOnly} key={`${activeId}-${version}`} id={activeId} modifier={modifier} modal={modal}
          onDetail={onDetail} onReveal={onReveal} onTotp={onTotp} onCopy={copy} onEdit={setEditor}
          onFavorite={async ({ hasTotp: _, ...entry }) => {
            await onSave({ ...entry, password: null, totp: null, favorite: !entry.favorite });
            setVersion((value) => value + 1);
          }}
          deleting={deletingId === activeId} setDeleting={(open) => setDeletingId(open ? activeId : null)}
          onDelete={async () => {
            await onDelete(activeId);
            setDeletingId(null);
            setNotice({ text: "已移入回收站" });
          }}
          onError={report} />
      ) : (
        <section className="ws-empty">
          {query ? <SearchX size={44} /> : filter.kind === "favorites" ? <Star size={44} /> : <KeyRound size={44} />}
          <h2>{query ? "没有匹配的条目" : filter.kind === "favorites" ? "暂无收藏" : "添加第一条登录信息"}</h2>
          <p>{query ? "试试其他网站、账号或标签" : filter.kind === "favorites"
            ? "点击条目详情中的星标，即可在这里快速找到它。" : "保存网站、用户名和密码，方便下次查找和复制。"}</p>
          {query ? (
            <button className="btn" onClick={() => onQuery("")}>清空搜索</button>
          ) : filter.kind === "favorites" ? (
            <button className="btn" onClick={() => choose({ kind: "all" })}>查看全部条目</button>
          ) : (
            <button className="btn primary" disabled={recordsReadOnly} onClick={() => setEditor(null)}><Plus size={16} />新建条目</button>
          )}
        </section>
      )}
      {editor !== undefined && (
        <WorkspaceEditor entry={editor} categories={categories.map(([name]) => name).filter(Boolean)}
          defaults={{
            category: filter.kind === "category" ? filter.value : "",
            tags: filter.kind === "tag" ? [filter.value] : [],
            favorite: filter.kind === "favorites",
          }}
          tags={tags.map(([name]) => name)} onGenerate={onGenerate}
          onSave={save} onClose={() => setEditor(undefined)} />
      )}
      {trashOpen && (
        <TrashDialog recordsReadOnly={recordsReadOnly} onListTrash={onListTrash} onRestoreEntry={onRestoreEntry} onPurge={onPurge}
          onClose={() => setTrashOpen(false)} />
      )}
      {notice && !modal && <div className="ws-toast" role={notice.error ? "alert" : "status"}>{notice.text}</div>}
    </main>
  );
}

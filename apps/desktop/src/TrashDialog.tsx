import { useEffect, useEffectEvent, useRef, useState } from "react";
import { RotateCcw, Trash2, X } from "lucide-react";
import type { Summary, WorkspaceProps } from "@xianvault/types";
import { Avatar, DeleteDialog } from "./WorkspaceDetail";

type Props = Pick<WorkspaceProps, "onListTrash" | "onRestoreEntry" | "onPurge" | "recordsReadOnly"> & {
  onClose: () => void;
};

export function TrashDialog({ recordsReadOnly, onListTrash, onRestoreEntry, onPurge, onClose }: Props) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [items, setItems] = useState<Summary[]>();
  const [deleting, setDeleting] = useState<Summary>();
  const [restoring, setRestoring] = useState<string>();
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const load = useEffectEvent(onListTrash);

  useEffect(() => {
    const node = dialog.current!;
    node.showModal();
    let active = true;
    void load().then(rows => {
      if (active) setItems(rows);
    }).catch(reason => {
      if (active) setError(reason instanceof Error ? reason.message : "无法读取回收站，请重新打开");
    });
    return () => {
      active = false;
      node.close();
    };
  }, []);

  function remove(id: string, message: string) {
    setItems(rows => rows?.filter(row => row.id !== id));
    setNotice(message);
  }

  async function restore(id: string) {
    if (restoring) return;
    setRestoring(id);
    setError("");
    setNotice("");
    try {
      await onRestoreEntry(id);
      remove(id, "条目已恢复到原分类");
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "无法恢复条目，请重试");
    } finally {
      setRestoring(undefined);
    }
  }

  return (
    <dialog className="dialog ws-trash" ref={dialog} aria-labelledby="ws-trash-title"
      onCancel={event => {
        event.preventDefault();
        if (!restoring && !deleting) onClose();
      }}>
      <header>
        <Trash2 size={19} />
        <h2 id="ws-trash-title">回收站</h2>
        <button type="button" className="icon-btn" aria-label="关闭回收站" disabled={!!restoring} onClick={onClose}>
          <X size={18} />
        </button>
      </header>
      <p className="ws-trash-info">条目会一直保留到你手动彻底删除。恢复后即可再次搜索和使用。</p>
      {error && <p className="error" role="alert">{error}</p>}
      {notice && <p className="ws-trash-notice" role="status">{notice}</p>}
      {!items && !error && <p role="status">正在读取回收站…</p>}
      {items?.length === 0 && (
        <div className="ws-empty">
          <Trash2 size={44} />
          <h2>回收站为空</h2>
        </div>
      )}
      {!!items?.length && (
        <ul aria-label="回收站条目">
          {items.map(item => (
            <li key={item.id}>
              <Avatar title={item.title} />
              <div className="ws-row-name">
                <strong className="ws-ellipsis" title={item.title} dir="auto">{item.title}</strong>
                <span className="ws-ellipsis" title={item.username} dir="auto">{item.username || "未填写用户名"}</span>
                {item.url && <span className="ws-ellipsis" title={item.url} dir="auto">{item.url}</span>}
              </div>
              <button className="btn" disabled={recordsReadOnly || !!restoring} onClick={() => void restore(item.id)}>
                <RotateCcw size={15} />{restoring === item.id ? "恢复中…" : "恢复"}
              </button>
              <button className="btn ghost" disabled={recordsReadOnly || !!restoring} onClick={() => {
                setError("");
                setNotice("");
                setDeleting(item);
              }}>彻底删除</button>
            </li>
          ))}
        </ul>
      )}
      {deleting && (
        <DeleteDialog title={deleting.title} username={deleting.username} url={deleting.url} permanent
          onClose={() => setDeleting(undefined)}
          onDelete={async () => {
            await onPurge(deleting.id);
            remove(deleting.id, "条目已彻底删除");
            setDeleting(undefined);
          }} />
      )}
    </dialog>
  );
}

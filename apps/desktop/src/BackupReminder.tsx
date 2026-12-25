import { useState } from "react";
import { Archive } from "lucide-react";

export function BackupReminder({ lastBackup, onBackup, onSnooze }: {
  lastBackup: number | null;
  onBackup: () => Promise<unknown>;
  onSnooze: () => Promise<unknown>;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  async function run(action: () => Promise<unknown>) {
    setBusy(true);
    setError("");
    try {
      await action();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "操作失败，请重试。");
    } finally {
      setBusy(false);
    }
  }

  return <section className="backup-reminder" aria-label="备份提醒">
    <Archive size={18} />
    <div>
      <strong>{lastBackup == null
        ? "本机还没有这个密码库的备份记录。"
        : `上次备份是 ${new Date(lastBackup * 1000).toLocaleDateString("zh-CN")}，建议重新导出。`}</strong>
      <p>密码库文件损坏或丢失时，只能从加密备份找回条目。请将备份存放到其他设备或磁盘。</p>
      {error && <p className="error" role="alert">{error}</p>}
    </div>
    <button className="btn ghost" disabled={busy} onClick={() => void run(onSnooze)}>7 天后提醒</button>
    <button className="btn primary" disabled={busy} onClick={() => void run(onBackup)}>立即备份</button>
  </section>;
}

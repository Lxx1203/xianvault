import { useState } from "react";
import type { Opened } from "./ipc";

export function IntegrityNotice({ warning, onConfirm }: {
  warning: NonNullable<Opened["integrityWarning"]>;
  onConfirm: () => Promise<void>;
}) {
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  async function confirm() {
    setBusy(true);
    setError("");
    try {
      await onConfirm();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "无法保存校验信息，请重新打开密码库。");
      setBusy(false);
    }
  }

  return <section className="integrity-notice" role="alert">
    <div>
      <strong>{warning === "missing"
        ? "缺少完整性校验信息。可能是旧版密码库，也可能有人移除了校验信息。无法判断条目是否曾被删除或回退。"
        : "密码库完整性校验失败。条目可能已被删除或替换为旧版本。"}</strong>
      <p>{confirming
        ? "将按当前条目建立新的校验信息。此操作无法找回已丢失的内容。"
        : "请核对全部条目和回收站。核对前暂停修改条目、导出和快捷搜索。如有异常，请在设置中恢复可信备份。"}</p>
      {error && <p className="error">{error}</p>}
    </div>
    {confirming ? <>
      <button className="btn" disabled={busy} onClick={() => { setError(""); setConfirming(false); }}>取消</button>
      <button className="btn primary" disabled={busy} onClick={() => void confirm()}>信任当前条目并建立校验</button>
    </> : <button className="btn" onClick={() => setConfirming(true)}>已核对条目</button>}
  </section>;
}

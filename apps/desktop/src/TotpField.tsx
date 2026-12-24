import { useEffect, useEffectEvent, useState } from "react";
import { Copy } from "lucide-react";
import type { TotpCode, WorkspaceProps } from "@xianvault/types";

interface TotpProps extends Pick<WorkspaceProps, "onTotp"> {
  id: string;
  onCopy: () => void;
}

export function TotpField({ modal, ...props }: TotpProps & { modal: boolean }) {
  const [visible, setVisible] = useState(false);

  useEffect(() => {
    const update = () => setVisible(!document.hidden && document.hasFocus());
    const hide = () => setVisible(false);
    update();
    window.addEventListener("blur", hide);
    window.addEventListener("focus", update);
    document.addEventListener("visibilitychange", update);
    return () => {
      window.removeEventListener("blur", hide);
      window.removeEventListener("focus", update);
      document.removeEventListener("visibilitychange", update);
    };
  }, []);

  // 离开详情时卸载验证码，重新聚焦后从当前时段开始。
  return (
    <div>
      <dt>动态验证码</dt>
      {visible && !modal ? <TotpValue {...props} /> : <dd className="ws-mask">••••••</dd>}
    </div>
  );
}

function TotpValue({ id, onTotp, onCopy }: TotpProps) {
  const [value, setValue] = useState<(TotpCode & { remaining: number }) | "error">();
  const [attempt, setAttempt] = useState(0);
  const load = useEffectEvent(() => onTotp(id));

  useEffect(() => {
    let active = true;
    let timer: ReturnType<typeof setTimeout>;

    async function refresh() {
      setValue(undefined);
      try {
        // 返回时可能恰好跨期，最多立即重试一次。
        for (let i = 0; i < 2; i++) {
          const result = await load();
          if (!active || tick(result)) return;
        }
        setValue("error");
      } catch {
        if (active) setValue("error");
      }
    }

    // 每秒只更新本地倒计时。系统校时或唤醒后，以实际时间判断是否跨期。
    function tick(result: TotpCode) {
      const now = Date.now();
      const remaining = result.expiresAt - Math.floor(now / 1000);
      if (remaining <= 0 || remaining > result.period) return false;
      setValue({ ...result, remaining });
      timer = setTimeout(() => {
        if (active && !tick(result)) void refresh();
      }, 1000 - now % 1000);
      return true;
    }

    queueMicrotask(() => { if (active) void refresh(); });
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [id, attempt]);

  if (value === "error") return <>
    <dd><span className="error" role="alert">验证码获取失败</span></dd>
    <dd className="ws-actions">
      <button className="btn ghost" onClick={() => setAttempt(n => n + 1)}>重试</button>
    </dd>
  </>;

  return <>
    <dd className="ws-totp">
      {value ? <>
        <span className="ws-secret">{value.code}</span>
        <span role="timer" aria-label="验证码剩余时间" className="ws-totp-time">
          <svg aria-hidden="true" width="16" height="16" viewBox="0 0 16 16" fill="none" strokeWidth="2">
            <circle cx="8" cy="8" r="6" stroke="var(--line)" />
            <circle cx="8" cy="8" r="6" stroke="var(--accent)" transform="rotate(-90 8 8)"
              pathLength="1" strokeDasharray="1" strokeDashoffset={1 - value.remaining / value.period} />
          </svg>
          {value.remaining} 秒
        </span>
      </> : <span className="ws-mask">••••••</span>}
    </dd>
    <dd className="ws-actions">
      <button className="icon-btn" aria-label="复制动态验证码" title="复制动态验证码" disabled={!value} onClick={onCopy}>
        <Copy size={16} />
      </button>
    </dd>
  </>;
}

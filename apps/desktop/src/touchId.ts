import { useEffect, useEffectEvent, useLayoutEffect, useMemo, useState } from "react";
import type { TouchId, TouchIdStatus } from "@xianvault/types";
import type { Client, Opened } from "./ipc";

export function touchIdFor(
  call: Client, vaults: string[], name: string | null, onUnlock: (opened: Opened) => void,
): TouchId | undefined {
  if (!name || !vaults.includes(name)) return;
  let pending: Promise<void> | undefined;
  return {
    status: () => call("touchIdStatus", { name }),
    unlock() {
      pending ??= call("unlockTouchId", { name }).then(onUnlock).finally(() => { pending = undefined; });
      return pending;
    },
    enable: password => call("enableTouchId", { password }),
    disable: () => call("disableTouchId", {}),
  };
}

// 每次进入快捷解锁只自动验证一次。重新聚焦和手动重试只刷新状态。
export function touchIdProbe(quick: boolean) {
  let version = 0;
  let automatic = quick;
  return {
    invalidate() { version++; },
    skipAuto() { automatic = false; },
    async check(read: TouchId["status"], receive: (status?: TouchIdStatus) => void, unlock: () => void) {
      const token = ++version;
      const status = await read().catch(() => undefined);
      if (token !== version) return;
      const prompt = automatic && status?.available && status.enabled;
      automatic = false;
      receive(status);
      if (prompt) unlock();
    },
  };
}

export function useTouchId(read: TouchId["status"] | undefined, busy: boolean, autoUnlock?: () => void) {
  // 系统暂时无法验证指纹时，仍需保留当前库的授权状态供设置页撤销。
  const [status, setStatus] = useState<TouchIdStatus>();
  const quick = !!autoUnlock;
  const probe = useMemo(() => touchIdProbe(quick), [quick]);
  const prompt = useEffectEvent(() => autoUnlock?.());

  useLayoutEffect(() => { setStatus(undefined); }, [probe, read]);
  useLayoutEffect(() => {
    if (!read || busy) probe.skipAuto();
    return probe.invalidate;
  }, [probe, read, busy]);
  useEffect(() => {
    if (!read || busy) return;
    let active = true;
    const refresh = () => { if (active) void probe.check(read, setStatus, prompt); };
    // StrictMode 会立即清理首次挂载，等清理结束再向主进程查询。
    queueMicrotask(refresh);
    window.addEventListener("focus", refresh);
    return () => {
      active = false;
      window.removeEventListener("focus", refresh);
    };
  }, [probe, read, busy]);

  function setEnabled(enabled: boolean) {
    setStatus(current => current && { ...current, enabled });
  }

  return { status, setEnabled, skipAuto: probe.skipAuto };
}

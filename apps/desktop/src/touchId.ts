import { useEffect, useEffectEvent, useLayoutEffect, useMemo, useState } from "react";
import type { TouchId } from "@xianvault/types";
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
    async check(read: TouchId["status"], receive: (enabled?: boolean) => void, unlock: () => void) {
      const token = ++version;
      const status = await read().catch(() => undefined);
      if (token !== version) return;
      const enabled = status?.available ? status.enabled : undefined;
      const prompt = automatic && enabled;
      automatic = false;
      receive(enabled);
      if (prompt) unlock();
    },
  };
}

export function useTouchId(read: TouchId["status"] | undefined, busy: boolean, autoUnlock?: () => void) {
  // undefined 表示正在探测、不可用或探测失败，均不展示入口。
  const [enabled, setEnabled] = useState<boolean>();
  const quick = !!autoUnlock;
  const probe = useMemo(() => touchIdProbe(quick), [quick]);
  const prompt = useEffectEvent(() => autoUnlock?.());

  useLayoutEffect(() => { setEnabled(undefined); }, [probe, read]);
  useLayoutEffect(() => {
    if (!read || busy) probe.skipAuto();
    return probe.invalidate;
  }, [probe, read, busy]);
  useEffect(() => {
    if (!read || busy) return;
    let active = true;
    const refresh = () => { if (active) void probe.check(read, setEnabled, prompt); };
    // StrictMode 会立即清理首次挂载，等清理结束再向主进程查询。
    queueMicrotask(refresh);
    window.addEventListener("focus", refresh);
    return () => {
      active = false;
      window.removeEventListener("focus", refresh);
    };
  }, [probe, read, busy]);

  return { enabled, setEnabled, skipAuto: probe.skipAuto };
}

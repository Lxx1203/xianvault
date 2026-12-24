import { useEffect, useEffectEvent } from "react";

// 两个窗口使用相同的空闲计时规则。只报告真实输入，每秒最多一次。
export function useActivity(enabled: boolean, report: () => Promise<unknown>) {
  const notify = useEffectEvent(report);
  useEffect(() => {
    if (!enabled) return;
    let last = 0;
    function activity(event: Event) {
      const now = Date.now();
      if (!event.isTrusted || (now >= last && now - last < 1000)) return;
      last = now;
      // 会话过期由 IPC 客户端处理，迟到的响应不能重置新会话。
      void notify().catch(() => {});
    }
    const events = ["keydown", "pointerdown", "pointermove", "wheel"];
    for (const event of events) window.addEventListener(event, activity, { passive: true, capture: true });
    return () => {
      for (const event of events) window.removeEventListener(event, activity, true);
    };
  }, [enabled]);
}

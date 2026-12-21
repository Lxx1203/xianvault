import type { PropsWithChildren } from "react";

export function AppShell({ children }: PropsWithChildren) {
  return (
    <main className="xv-shell">
      {children ?? (
        <div className="xv-placeholder">
          <svg width="56" height="56" viewBox="0 0 64 64" aria-hidden="true">
            <rect width="64" height="64" rx="15" fill="#0D5D56" />
            <path
              d="M14 14h11l7 11 7-11h11L38 32l12 18H39L32 39l-7 11H14l12-18Z"
              fill="#fff"
            />
          </svg>
          <h1>XianVault</h1>
          <p>当前仅为工程骨架，尚未接入密码库。</p>
        </div>
      )}
    </main>
  );
}

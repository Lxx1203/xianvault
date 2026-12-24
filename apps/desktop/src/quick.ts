import { invoke } from "@tauri-apps/api/core";
import type { Summary, Theme } from "@xianvault/types";

export type Hit = Pick<Summary, "id" | "title" | "username" | "url" | "favorite">;
export type Field = "password" | "username";
type Results = { theme: Theme; entries: Hit[] };

// 快捷窗口只使用专属命令。会话由 Rust 从窗口标签确定。
export function quickClient() {
  let version = 0;
  let closed = false;
  let copying = false;

  async function close() {
    if (closed) return;
    closed = true;
    version++;
    try {
      await invoke<void>("close_quick");
    } catch {
      closed = false;
      throw new Error("无法关闭快捷搜索，请重试");
    }
  }

  async function send<T>(request: object) {
    if (closed) throw new Error("快捷搜索已关闭");
    try {
      return await invoke<T>("quick", { request });
    } catch (cause) {
      if (cause === "SESSION_EXPIRED" || cause === "会话已切换") {
        await close();
        throw new Error("密码库已锁定");
      }
      throw new Error(typeof cause === "string" && /^[\u4e00-\u9fff]/.test(cause)
        ? cause : "操作失败，请重试");
    }
  }

  return {
    close,
    activity: () => send<boolean>({ action: "activity" }),
    async search(query: string) {
      const token = ++version;
      try {
        const results = await send<Results>({ action: "search", query });
        if (token === version) return results;
      } catch (error) {
        if (token === version) throw error;
      }
    },
    async copy(id: string, field: Field) {
      if (copying || closed) return;
      copying = true;
      try {
        await send<boolean>({ action: "copy", id, field });
        await close();
      } finally {
        copying = false;
      }
    },
  };
}

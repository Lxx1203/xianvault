import { invoke } from "@tauri-apps/api/core";
import type {
  BackupInfo, BackupSaved, CopyField, Detail, EntryInput, GeneratorOptions, Preferences, Summary, TotpCode, TouchIdStatus,
} from "@xianvault/types";

export interface Status {
  session: number;
  preferences: Preferences;
  vaults: string[];
  vaultName: string | null;
}

interface EntryList {
  entries: Summary[];
  trashCount: number;
}

export interface Opened extends EntryList {
  status: Status;
  lastBackup: number | null;
  integrityWarning: "missing" | "mismatch" | "damaged" | null;
  /** 解锁时跳过的无法读取的记录数。 */
  damagedCount: number;
  backupDue: boolean;
}

interface Commands {
  create: [{ password: string }, Opened];
  unlock: [{ name: string; password: string }, Opened];
  touchIdStatus: [{ name: string }, TouchIdStatus];
  unlockTouchId: [{ name: string }, Opened];
  enableTouchId: [{ password: string }, boolean];
  disableTouchId: [object, boolean];
  restore: [{ password: string }, Opened | false];
  configure: [{ preferences: Preferences }, boolean];
  activity: [object, boolean];
  confirmRecords: [object, boolean];
  changePassword: [{ current: string; password: string }, boolean];
  backup: [object, BackupSaved | false];
  snoozeBackup: [object, boolean];
  verifyBackup: [{ password: string }, BackupInfo | false];
  search: [{ query: string }, Summary[]];
  save: [{ input: EntryInput }, { id: string; entries: Summary[] }];
  delete: [{ id: string }, EntryList];
  trash: [object, Summary[]];
  restoreEntry: [{ id: string }, EntryList];
  purge: [{ id: string }, EntryList];
  detail: [{ id: string }, Detail];
  reveal: [{ id: string }, string];
  totp: [{ id: string }, TotpCode];
  copy: [{ id: string; field: CopyField }, boolean];
  generate: [{ options: GeneratorOptions }, string];
}

export function lock() {
  return invoke<Status>("lock");
}

export function openQuick(session: number | null, hideMain: boolean) {
  return invoke<void>("open_quick", { session, hideMain });
}

export function quickShortcut() {
  return invoke<string | null>("quick_shortcut");
}

// Every reply belongs to exactly one view, including replies from native dialogs.
export function client(session: number, current: () => boolean, onExpired: () => void) {
  return async <K extends keyof Commands>(
    action: K, args: Commands[K][0],
  ): Promise<Commands[K][1]> => {
    if (!current()) throw new Error("会话已结束");
    try {
      const response = await invoke<Commands[K][1]>("vault", {
        session, request: { action, ...args },
      });
      if (!current()) throw new Error("会话已结束");
      return response;
    } catch (cause) {
      if (cause === "SESSION_EXPIRED" || !current()) {
        if (current()) onExpired();
        throw new Error("密码库已锁定");
      }
      // Native business errors use fixed, localized messages. Never display IPC internals.
      throw new Error(typeof cause === "string" && /^[\u4e00-\u9fff]/.test(cause)
        ? cause : "操作失败，请重试");
    }
  };
}

export type Client = ReturnType<typeof client>;

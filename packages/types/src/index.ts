export type Theme = "light" | "dark";

export interface Preferences {
  theme: Theme;
  idleMinutes: number;
  clipboardSeconds: number;
}

export interface TouchIdStatus {
  available: boolean;
  enabled: boolean;
}

export interface TouchId {
  status: () => Promise<TouchIdStatus>;
  unlock: () => Promise<void>;
  enable: (password: string) => Promise<boolean>;
  disable: () => Promise<boolean>;
}

export interface Summary {
  id: string;
  title: string;
  url: string;
  username: string;
  category: string;
  tags: string[];
  favorite: boolean;
}

export interface Detail extends Summary {
  notes: string;
  hasTotp: boolean;
}

export interface TotpCode {
  code: string;
  /** Unix time in seconds, exclusive. */
  expiresAt: number;
  period: number;
}

export type CopyField = "password" | "username" | "totp";

export interface EntryInput extends Omit<Detail, "id" | "hasTotp"> {
  id: string | null;
  /** Keep the existing password when editing. */
  password: string | null;
  /** null keeps the existing key, "" removes it, any other value sets a new key. */
  totp: string | null;
}

export interface GeneratorOptions {
  length: number;
  uppercase: boolean;
  lowercase: boolean;
  digits: boolean;
  symbols: boolean;
  excludeAmbiguous: boolean;
}

interface ThemeProps {
  theme: Theme;
  onTheme: (theme: Theme) => void;
  themePending?: boolean;
}

export interface WorkspaceProps extends ThemeProps {
  recordsReadOnly: boolean;
  entries: Summary[];
  trashCount: number;
  query: string;
  onQuery: (query: string) => void;
  matches: Summary[];
  onDetail: (id: string) => Promise<Detail>;
  onReveal: (id: string) => Promise<string>;
  onTotp: (id: string) => Promise<TotpCode>;
  onCopy: (id: string, field: CopyField) => Promise<void>;
  onSave: (input: EntryInput) => Promise<string>;
  onDelete: (id: string) => Promise<void>;
  onListTrash: () => Promise<Summary[]>;
  onRestoreEntry: (id: string) => Promise<void>;
  onPurge: (id: string) => Promise<void>;
  onGenerate: (options: GeneratorOptions) => Promise<string>;
  onLock: () => void;
  onSettings: () => void;
  onQuick: () => void;
  shortcut: string | null;
  settingsOpen: boolean;
}

export interface BackupInfo {
  entries: number;
  trashed: number;
}

export interface BackupSaved {
  /** 本机导出时间，Unix 秒。 */
  savedAt: number;
  recorded: boolean;
}

interface BackupActions {
  onVerifyBackup: (password: string) => Promise<BackupInfo | false>;
  onRestore: (password: string) => Promise<boolean>;
}

export interface AccessProps extends BackupActions, ThemeProps {
  onCancelQuick?: () => void;
  touchId?: Pick<TouchId, "status" | "unlock">;
  vaults: string[];
  onSwitch: (vaultName: string) => void;
  vaultName: string | null;
  onCreate: (password: string) => Promise<void>;
  onUnlock: (password: string) => Promise<void>;
}

export interface SettingsProps extends BackupActions {
  touchId?: Pick<TouchId, "status" | "enable" | "disable">;
  preferences: Preferences;
  onPreferences: (value: Preferences) => Promise<void>;
  onChangePassword: (current: string, newPassword: string) => Promise<void>;
  lastBackup: number | null;
  onBackup: () => Promise<BackupSaved | false>;
  onClose: () => void;
}

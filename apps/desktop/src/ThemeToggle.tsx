import { Moon, Sun } from "lucide-react";
import type { Theme } from "@xianvault/types";

export function ThemeToggle({ theme, onTheme, disabled }: {
  theme: Theme;
  onTheme: (theme: Theme) => void;
  disabled?: boolean;
}) {
  const next = theme === "dark" ? "light" : "dark";
  const label = next === "light" ? "切换到浅色主题" : "切换到深色主题";
  return (
    <button type="button" className="icon-btn" title={label} aria-label={label} disabled={disabled}
      onClick={() => onTheme(next)}>
      {next === "light" ? <Sun size={18} /> : <Moon size={18} />}
    </button>
  );
}

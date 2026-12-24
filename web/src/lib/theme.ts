import { createSignal } from "solid-js";

export type ThemePreference = "system" | "light" | "dark";

const STORAGE_KEY = "r3panel.theme";
const [theme, setThemeSignal] = createSignal<ThemePreference>("system");

export { theme };

function applyTheme(preference: ThemePreference): void {
  if (preference === "system") {
    document.documentElement.removeAttribute("data-theme");
  } else {
    document.documentElement.dataset.theme = preference;
  }
}

export function initTheme(): void {
  let preference: ThemePreference = "system";
  try {
    const stored = localStorage.getItem(STORAGE_KEY);
    if (stored === "light" || stored === "dark" || stored === "system") {
      preference = stored;
    }
  } catch {
    // Storage can be unavailable in hardened/private contexts; follow the OS.
  }
  setThemeSignal(preference);
  applyTheme(preference);
}

export function setTheme(preference: ThemePreference): void {
  setThemeSignal(preference);
  applyTheme(preference);
  try {
    localStorage.setItem(STORAGE_KEY, preference);
  } catch {
    // Keep the in-memory preference even when storage is unavailable.
  }
}

export type ThemePreference = "system" | "light" | "dark";

const media = () => (typeof window !== "undefined" && window.matchMedia ? window.matchMedia("(prefers-color-scheme: dark)") : null);

export function resolveTheme(pref: ThemePreference): "light" | "dark" {
  if (pref !== "system") return pref;
  return media()?.matches ? "dark" : "light";
}

let current: ThemePreference = "system";

export function applyTheme(pref: ThemePreference) {
  current = pref;
  document.documentElement.dataset.theme = resolveTheme(pref);
}

/** Keep "system" in sync with OS changes. */
export function watchSystemTheme() {
  const mq = media();
  const listener = () => current === "system" && applyTheme("system");
  mq?.addEventListener?.("change", listener);
  return () => mq?.removeEventListener?.("change", listener);
}

/** Applies a theme setting ("dark", "light" or "system") to the document. */
export function applyTheme(theme: string | undefined): () => void {
  const media = window.matchMedia("(prefers-color-scheme: light)");
  const apply = () => {
    const resolved = theme === "system" ? (media.matches ? "light" : "dark") : theme || "dark";
    document.documentElement.dataset.theme = resolved;
  };
  apply();
  media.addEventListener("change", apply);
  return () => media.removeEventListener("change", apply);
}

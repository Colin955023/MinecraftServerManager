try {
  const saved = localStorage.getItem("theme");
  if (saved === "light" || saved === "dark") {
    const meta = document.querySelector('meta[name="color-scheme"]');
    if (meta) meta.content = saved;
  }
} catch {
}

try {
  const savedTheme = localStorage.getItem("theme");
  if (savedTheme === "light" || savedTheme === "dark") {
    const meta = document.querySelector('meta[name="color-scheme"]');
    if (meta) meta.content = savedTheme;
  }

  const normalizeLang = (raw) => {
    const value = String(raw || "").trim().toLowerCase();
    if (!value) return "";
    if (value === "en" || value.startsWith("en-")) return "en";
    if (
      value === "zh-tw" ||
      value === "zh-hk" ||
      value === "zh-mo" ||
      value.startsWith("zh-tw-") ||
      value.startsWith("zh-hk-") ||
      value.startsWith("zh-mo-") ||
      value.startsWith("zh-hant")
    ) {
      return "zh-TW";
    }
    return "";
  };

  const params = new URLSearchParams(location.search);
  let lang = normalizeLang(params.get("lang"));
  if (!lang) {
    lang = normalizeLang(localStorage.getItem("lang"));
  }
  if (!lang) {
    const prefs = Array.isArray(navigator.languages) && navigator.languages.length
      ? navigator.languages
      : [navigator.language || ""];
    for (const pref of prefs) {
      const hit = normalizeLang(pref);
      if (hit) {
        lang = hit;
        break;
      }
    }
  }

  const resolved = lang === "zh-TW" ? "zh-TW" : "en";
  document.documentElement.dataset.siteLang = resolved;
  document.documentElement.lang = resolved === "zh-TW" ? "zh-Hant" : "en";
} catch {
  document.documentElement.dataset.siteLang = "en";
  document.documentElement.lang = "en";
}

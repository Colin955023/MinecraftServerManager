(() => {
  const root = document.documentElement;
  const lang = root.dataset.siteLang === "zh-TW" ? "zh-TW" : "en";

  const ZH_META = {
    title: "Minecraft 伺服器管理器 v3.1.0 — Windows 原生管理工具",
    description:
      "以 Rust 與 Slint 打造的免解壓縮單一執行檔 Windows 10/11 Minecraft 伺服器管理工具：支援 Paper、Fabric、Quilt、Forge、NeoForge、執行中與排程備份、核心一鍵升級、.mrpack 模組包匯入、Modrinth 模組與 Paper 外掛管理、試用模式，以及 winget Java 管理與更新。",
    ogTitle: "Minecraft 伺服器管理器 — Windows 原生管理工具",
    ogDescription:
      "支援 Paper/Fabric/Quilt/Forge/NeoForge、執行中與排程備份、核心一鍵升級、.mrpack 模組包匯入、Modrinth 模組與 Paper 外掛管理、試用模式，以及 winget Java 管理與更新的 Windows 10/11 單一執行檔工具。",
    ogLocale: "zh_TW",
    ogImageAlt: "Minecraft 伺服器管理器的管理伺服器頁面",
  };

  if (lang === "zh-TW") {
    const tmpl = document.getElementById("zh-tw-template");
    if (tmpl instanceof HTMLTemplateElement) {
      const clone = tmpl.content.cloneNode(true);
      const keep = [];
      for (const node of document.body.childNodes) {
        if (node instanceof HTMLTemplateElement && node.id === "zh-tw-template") {
          keep.push(node);
        }
      }
      document.body.replaceChildren(clone, ...keep);
    }

    document.title = ZH_META.title;
    const setMeta = (selector, value) => {
      const el = document.querySelector(selector);
      if (el) el.setAttribute("content", value);
    };
    setMeta('meta[name="description"]', ZH_META.description);
    setMeta('meta[property="og:title"]', ZH_META.ogTitle);
    setMeta('meta[property="og:description"]', ZH_META.ogDescription);
    setMeta('meta[property="og:locale"]', ZH_META.ogLocale);
    setMeta('meta[property="og:image:alt"]', ZH_META.ogImageAlt);
  }

  root.dataset.i18nReady = "1";

  const langBtn = document.getElementById("site-lang-toggle");
  if (langBtn) {
    langBtn.addEventListener("click", () => {
      const next = lang === "zh-TW" ? "en" : "zh-TW";
      try {
        localStorage.setItem("lang", next);
      } catch {
      }
      const url = new URL(location.href);
      url.searchParams.set("lang", next);
      history.replaceState(null, "", url.toString());
      location.reload();
    });
  }
})();

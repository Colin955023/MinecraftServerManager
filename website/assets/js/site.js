async function copyPlainText(text) {
  if (!navigator.clipboard?.writeText) return false;
  try {
    await navigator.clipboard.writeText(String(text ?? ""));
    return true;
  } catch {
    return false;
  }
}

const IS_EN = (document.documentElement.lang || "").toLowerCase().startsWith("en");
const THEME_STORAGE_KEY = "theme";

const stageGroups = new Map();

function initSiteThemeSwitcher() {
  const meta = document.querySelector('meta[name="color-scheme"]');
  const toggleBtn = document.getElementById("site-theme-toggle");
  if (!meta || !toggleBtn) return;

  const themeColorMetas = [...document.querySelectorAll('meta[name="theme-color"][media]')];
  const themeColors = Object.fromEntries(
    themeColorMetas.map((m) => [m.media.includes("dark") ? "dark" : "light", m.content])
  );

  const darkQuery = window.matchMedia("(prefers-color-scheme: dark)");

  function readSavedTheme() {
    try {
      const saved = localStorage.getItem(THEME_STORAGE_KEY);
      return saved === "light" || saved === "dark" ? saved : null;
    } catch {
      return null;
    }
  }

  function getEffectiveTheme(saved) {
    if (saved === "light" || saved === "dark") return saved;
    return darkQuery.matches ? "dark" : "light";
  }

  function syncThemeUI() {
    const saved = readSavedTheme();
    const effective = getEffectiveTheme(saved);
    meta.setAttribute("content", saved || "light dark");
    for (const m of themeColorMetas) {
      const own = m.media.includes("dark") ? "dark" : "light";
      m.content = themeColors[saved ?? own];
    }
    toggleBtn.setAttribute("aria-pressed", effective === "dark" ? "true" : "false");
    const labelEl = toggleBtn.querySelector("span");
    if (labelEl) {
      labelEl.textContent = IS_EN
        ? effective === "dark"
          ? "Dark theme"
          : "Light theme"
        : effective === "dark"
          ? "深色主題"
          : "淺色主題";
    }
  }

  toggleBtn.addEventListener("click", () => {
    const current = getEffectiveTheme(readSavedTheme());
    const next = current === "dark" ? "light" : "dark";
    const systemTheme = darkQuery.matches ? "dark" : "light";

    try {
      if (next === systemTheme) {
        localStorage.removeItem(THEME_STORAGE_KEY);
      } else {
        localStorage.setItem(THEME_STORAGE_KEY, next);
      }
    } catch {
    }
    syncThemeUI();
  });

  window.addEventListener("storage", (e) => {
    if (e.key === THEME_STORAGE_KEY || e.key === null) {
      syncThemeUI();
    }
  });

  darkQuery.addEventListener("change", () => {
    syncThemeUI();
  });

  syncThemeUI();
}

function initResponsiveNavbar() {
  const header = document.getElementById("site-header");
  const toggle = document.getElementById("site-nav-toggle");
  const menu = document.getElementById("site-nav-menu");
  if (!header || !toggle || !menu) return;

  menu.addEventListener("toggle", (e) => {
    toggle.setAttribute("aria-expanded", String(e.newState === "open"));
  });

  matchMedia("(width >= 54rem)").addEventListener("change", (e) => {
    if (e.matches && menu.matches(":popover-open")) menu.hidePopover();
  });

  menu.addEventListener("click", (e) => {
    if (e.target instanceof Element && e.target.closest("a") && menu.matches(":popover-open")) {
      menu.hidePopover();
    }
  });

  if (!CSS.supports("container-type", "scroll-state")) {
    let lastY = window.scrollY;
    addEventListener(
      "scroll",
      () => {
        const y = scrollY;
        if (y <= 40 || y < lastY - 4) header.classList.remove("is-hidden");
        else if (y > lastY + 12 && y > 88) header.classList.add("is-hidden");
        lastY = y;
      },
      { passive: true }
    );
  }

  if (!CSS.supports("scroll-target-group", "auto")) {
    const pairs = [...menu.querySelectorAll('a[href^="#"]')]
      .map((link) => ({ link, sec: document.getElementById(link.hash.slice(1)) }))
      .filter((pair) => pair.sec);
    const visibleIds = new Set();
    const observer = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (entry.isIntersecting) visibleIds.add(entry.target.id);
          else visibleIds.delete(entry.target.id);
        }
        const active = pairs.find((pair) => visibleIds.has(pair.sec.id));
        for (const pair of pairs) {
          if (pair === active) pair.link.setAttribute("aria-current", "true");
          else pair.link.removeAttribute("aria-current");
        }
      },
      { rootMargin: "-20% 0px -65% 0px" }
    );
    pairs.forEach((pair) => observer.observe(pair.sec));
  }
}

function readSlideItems(panel) {
  const items = [];
  const previewBtn = panel.querySelector(".stage-preview-btn");
  const previewImg = previewBtn?.querySelector("img");
  if (previewBtn && previewImg) {
    items.push({
      src: previewBtn.dataset.shotSrc || previewImg.getAttribute("src") || "",
      srcset: previewImg.getAttribute("srcset") || "",
      width: Number(previewImg.getAttribute("width")) || 1688,
      height: Number(previewImg.getAttribute("height")) || 990,
      alt: previewImg.getAttribute("alt") || "",
      title: previewBtn.dataset.shotTitle || panel.querySelector(".stage-title")?.textContent?.trim() || "",
      desc: previewBtn.dataset.shotDesc || panel.querySelector(".stage-desc")?.textContent?.trim() || "",
    });
  }
  for (const el of panel.querySelectorAll(".stage-data > span")) {
    items.push({
      src: el.dataset.shotSrc || "",
      srcset: el.dataset.shotSrcset || "",
      width: Number(el.dataset.shotWidth) || 1688,
      height: Number(el.dataset.shotHeight) || 990,
      alt: el.dataset.shotAlt || "",
      title: el.dataset.shotTitle || "",
      desc: el.dataset.shotDesc || "",
    });
  }
  return items;
}

function initScreenshotStage() {
  const tablist = document.querySelector(".stage-tabs");
  if (!tablist) return;

  const tabs = [...tablist.querySelectorAll(".stage-tab")];
  const panels = [...document.querySelectorAll(".stage-panel")];
  if (tabs.length === 0 || panels.length === 0) return;

  const hasFocusGroup = Object.hasOwn(HTMLElement.prototype, "focusGroup");
  if (!hasFocusGroup) {
    tablist.setAttribute("role", "tablist");
    for (const tab of tabs) {
      tab.setAttribute("role", "tab");
    }
  }

  function selectTab(targetTab, { moveFocus = false } = {}) {
    if (!targetTab) return;
    for (const tab of tabs) {
      const selected = tab === targetTab;
      tab.setAttribute("aria-selected", String(selected));
      tab.toggleAttribute("focusgroupstart", selected);
      if (!hasFocusGroup) {
        tab.tabIndex = selected ? 0 : -1;
      }
    }

    for (const panel of panels) {
      const match = panel.getAttribute("aria-labelledby") === targetTab.id;
      if (match) {
        panel.removeAttribute("hidden");
      } else {
        panel.setAttribute("hidden", "until-found");
      }
    }

    targetTab.scrollIntoView({ block: "nearest", inline: "nearest", container: "nearest" });
    if (moveFocus) targetTab.focus();
  }

  for (const tab of tabs) {
    tab.addEventListener("click", () => selectTab(tab));
    tab.addEventListener("focus", () => {
      if (tab.getAttribute("aria-selected") !== "true") {
        selectTab(tab);
      }
    });
  }

  if (!hasFocusGroup) {
    tablist.addEventListener("keydown", (e) => {
      const idx = tabs.indexOf(document.activeElement);
      if (idx === -1) return;
      let nextIdx = -1;
      if (e.key === "ArrowRight") nextIdx = (idx + 1) % tabs.length;
      else if (e.key === "ArrowLeft") nextIdx = (idx - 1 + tabs.length) % tabs.length;
      else if (e.key === "Home") nextIdx = 0;
      else if (e.key === "End") nextIdx = tabs.length - 1;
      if (nextIdx >= 0) {
        e.preventDefault();
        selectTab(tabs[nextIdx], { moveFocus: true });
      }
    });
  }

  for (const panel of panels) {
    panel.addEventListener("beforematch", () => {
      const ownerId = panel.getAttribute("aria-labelledby");
      const ownerTab = tabs.find((t) => t.id === ownerId);
      if (ownerTab) selectTab(ownerTab);
    });

    const previewBtn = panel.querySelector(".stage-preview-btn");
    const previewImg = previewBtn?.querySelector("img");
    const titleEl = panel.querySelector(".stage-title");
    const descEl = panel.querySelector(".stage-desc");
    const counterEl = panel.querySelector(".stage-counter");
    const prevBtn = panel.querySelector(".stage-prev");
    const nextBtn = panel.querySelector(".stage-next");
    const items = readSlideItems(panel);
    const groupId = previewBtn?.dataset.shotGroup || panel.id;

    if (items.length === 0) continue;

    let currentIndex = 0;

    function renderSlide(idx, { isInit = false } = {}) {
      currentIndex = (idx + items.length) % items.length;
      const item = items[currentIndex];
      if (previewImg && item.src) {
        if (!isInit) previewImg.removeAttribute("loading");
        if (item.srcset) previewImg.srcset = item.srcset;
        previewImg.src = item.src;
        previewImg.alt = item.alt || item.title;
        previewImg.width = item.width;
        previewImg.height = item.height;
      }
      if (previewBtn) {
        previewBtn.dataset.shotIndex = String(currentIndex);
        previewBtn.dataset.shotSrc = item.src;
        previewBtn.dataset.shotTitle = item.title;
        previewBtn.dataset.shotDesc = item.desc;
      }
      if (titleEl) titleEl.textContent = item.title;
      if (descEl) descEl.textContent = item.desc;
      if (counterEl) counterEl.textContent = `${currentIndex + 1} / ${items.length}`;
    }

    stageGroups.set(groupId, {
      items,
      setIndex: renderSlide,
    });

    prevBtn?.addEventListener("click", () => renderSlide(currentIndex - 1));
    nextBtn?.addEventListener("click", () => renderSlide(currentIndex + 1));

    panel.addEventListener("keydown", (e) => {
      if (e.target instanceof Element && e.target.closest(".stage-tabs")) return;
      if (e.key === "ArrowLeft") {
        e.preventDefault();
        renderSlide(currentIndex - 1);
      } else if (e.key === "ArrowRight") {
        e.preventDefault();
        renderSlide(currentIndex + 1);
      }
    });

    renderSlide(0, { isInit: true });
  }

  const initialTab = tabs.find((t) => t.getAttribute("aria-selected") === "true") || tabs[0];
  selectTab(initialTab);
}

function initCopyButtons() {
  const timers = new WeakMap();
  let lastMessage = "";

  function reportCopy(btn, ok, msg) {
    const status = btn.nextElementSibling;
    const prevTimer = timers.get(btn);
    if (prevTimer) clearTimeout(prevTimer);

    btn.toggleAttribute("data-copied", ok);
    btn.toggleAttribute("data-failed", !ok);

    if (status && status.classList.contains("copy-status")) {
      const spokenMsg = msg === lastMessage ? `${msg}\u00A0` : msg;
      lastMessage = msg;
      status.textContent = "";
      requestAnimationFrame(() => {
        status.textContent = spokenMsg;
      });
    }

    timers.set(
      btn,
      setTimeout(() => {
        btn.removeAttribute("data-copied");
        btn.removeAttribute("data-failed");
        if (status && status.classList.contains("copy-status")) {
          status.textContent = "";
        }
      }, 2000)
    );
  }

  async function handleCopy(btn, target) {
    if (!btn || !target) return;
    const content = (target.innerText || target.textContent || "").trim();
    if (!content) return;

    const ok = await copyPlainText(content);
    reportCopy(btn, ok, IS_EN ? (ok ? "Copied" : "Copy failed") : ok ? "已複製" : "複製失敗");
  }

  const targets = new Set();
  document.querySelectorAll('.copy-btn[command="--copy"]').forEach((btn) => {
    const target = document.getElementById(btn.getAttribute("commandfor") ?? "");
    if (!target || targets.has(target)) return;
    targets.add(target);
    target.addEventListener("command", (e) => {
      if (e.command === "--copy" && e.source instanceof HTMLButtonElement && e.source.classList.contains("copy-btn")) {
        handleCopy(e.source, target);
      }
    });
  });
}

function initInvokerCommandsFallback() {
  if ("CommandEvent" in window) return;
  document.addEventListener("click", (e) => {
    if (e.defaultPrevented) return;
    const source = e.target instanceof Element ? e.target.closest("button[commandfor][command]") : null;
    if (!source) return;
    const target = document.getElementById(source.getAttribute("commandfor"));
    if (!target) return;
    const command = source.getAttribute("command");
    const event = new Event("command", { cancelable: true });
    Object.defineProperties(event, { command: { value: command }, source: { value: source } });
    if (!target.dispatchEvent(event)) return;
    if (target instanceof HTMLDialogElement) {
      if (command === "show-modal" && !target.open) target.showModal();
      else if (command === "close" && target.open) target.close();
    }
  });
}

function initLightbox() {
  const dialog = document.getElementById("screenshot-lightbox");
  if (!dialog) return;

  const titleEl = document.getElementById("lightbox-title");
  const imgEl = document.getElementById("lightbox-img");
  const descEl = document.getElementById("lightbox-desc");
  const counterEl = document.getElementById("lightbox-counter");
  const prevBtn = document.getElementById("lightbox-prev");
  const nextBtn = document.getElementById("lightbox-next");

  let activeGroupId = null;
  let activeItems = [];
  let activeIndex = 0;

  function renderLightboxItem(idx) {
    if (activeItems.length === 0) return;
    activeIndex = (idx + activeItems.length) % activeItems.length;
    const item = activeItems[activeIndex];
    if (titleEl) titleEl.textContent = item.title || (IS_EN ? "Preview" : "畫面預覽");
    if (descEl) descEl.textContent = item.desc || "";
    if (imgEl && item.src) {
      imgEl.src = item.src;
      imgEl.alt = item.alt || item.title || "";
      imgEl.width = item.width || 1688;
      imgEl.height = item.height || 990;
    }
    const multi = activeItems.length > 1;
    if (prevBtn) prevBtn.hidden = !multi;
    if (nextBtn) nextBtn.hidden = !multi;
    if (counterEl) {
      counterEl.textContent = multi ? `${activeIndex + 1} / ${activeItems.length}` : "";
    }
    if (activeGroupId && stageGroups.has(activeGroupId)) {
      stageGroups.get(activeGroupId).setIndex(activeIndex);
    }
  }

  function openFromButton(btn) {
    const groupId = btn.dataset.shotGroup || "";
    if (groupId && stageGroups.has(groupId)) {
      activeGroupId = groupId;
      activeItems = stageGroups.get(groupId).items;
      renderLightboxItem(Number(btn.dataset.shotIndex) || 0);
      return;
    }
    const innerImg = btn.querySelector("img");
    activeGroupId = null;
    activeItems = [
      {
        src: btn.dataset.shotSrc || "",
        title: btn.dataset.shotTitle || (IS_EN ? "Preview" : "畫面預覽"),
        desc: btn.dataset.shotDesc || "",
        alt: innerImg ? innerImg.alt : btn.dataset.shotTitle || "",
        width: Number(innerImg?.getAttribute("width")) || 1688,
        height: Number(innerImg?.getAttribute("height")) || 990,
      },
    ];
    renderLightboxItem(0);
  }

  prevBtn?.addEventListener("click", () => renderLightboxItem(activeIndex - 1));
  nextBtn?.addEventListener("click", () => renderLightboxItem(activeIndex + 1));

  dialog.addEventListener("keydown", (e) => {
    if (activeItems.length <= 1) return;
    if (e.key === "ArrowLeft") {
      e.preventDefault();
      renderLightboxItem(activeIndex - 1);
    } else if (e.key === "ArrowRight") {
      e.preventDefault();
      renderLightboxItem(activeIndex + 1);
    }
  });

  dialog.addEventListener("command", (e) => {
    if (clearSrcTimer) {
      clearTimeout(clearSrcTimer);
      clearSrcTimer = null;
    }
    if (e.command === "show-modal" && e.source instanceof HTMLElement) openFromButton(e.source);
  });

  let clearSrcTimer = null;
  dialog.addEventListener("close", () => {
    if (!imgEl) return;
    if (clearSrcTimer) clearTimeout(clearSrcTimer);
    clearSrcTimer = setTimeout(() => {
      if (!dialog.open) imgEl.removeAttribute("src");
      clearSrcTimer = null;
    }, 260);
  });

  if (!("closedBy" in HTMLDialogElement.prototype)) {
    dialog.addEventListener("click", (e) => {
      if (e.target !== dialog) return;
      const rect = dialog.getBoundingClientRect();
      const isDialogContent =
        rect.top <= e.clientY &&
        e.clientY <= rect.top + rect.height &&
        rect.left <= e.clientX &&
        e.clientX <= rect.left + rect.width;
      if (isDialogContent) return;
      dialog.close();
    });
  }
}

initSiteThemeSwitcher();
initInvokerCommandsFallback();
initResponsiveNavbar();
initScreenshotStage();
initCopyButtons();
initLightbox();

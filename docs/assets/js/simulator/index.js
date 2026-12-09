// innerHTML 規則：字串插值一律經 escHtml；僅數字與程式內常數可直接插值；純文字內容改用 textContent
import {
  DANGEROUS_JVM_PREFIXES,
  DEFAULT_PROPERTIES,
  JVM_PRESETS_G1,
  JVM_PRESETS_ZGC,
  LOADER_VERSIONS,
  MC_JAVA_MAP,
  MODRINTH_CATALOG,
  MRPACK_DEMO,
  SYSTEM_MEMORY_MB,
  UPGRADE_LOADER_VERSIONS,
  UPGRADE_MC_VERSIONS,
  createInitialState
} from "./data.js";
import { copyPlainText } from "../util.js";
import { escHtml, formatDuration, naturalCompare, nowDateTimeStr, nowTimeStr } from "./util.js";

const INFOBAR_ICONS = { success: "✓", warn: "⚠", error: "✕", info: "ℹ" };
// 對應主程式 NotificationPresentation.GetDefaultTitle：未指定標題時的預設標題
const DEFAULT_NOTIFY_TITLES = { success: "完成", warn: "警告", error: "錯誤", info: "提示" };
// 排程備份示範加速：1 小時以 10 秒計算
const SIM_HOUR_MS = 10_000;
// 手動／排程備份示範耗時
const SIM_BACKUP_MS = 3_200;

const pad2 = (n) => String(n).padStart(2, "0");

/** 對應 ServerBackupService.TimestampFormat（yyyyMMdd-HHmmss） */
function backupTimestamp(d = new Date()) {
  return `${d.getFullYear()}${pad2(d.getMonth() + 1)}${pad2(d.getDate())}-${pad2(d.getHours())}${pad2(d.getMinutes())}${pad2(d.getSeconds())}`;
}

/** 解析「yyyy-MM-dd HH:mm」本機時間字串 */
function parseLocalDateTime(text) {
  const m = /^(\d{4})-(\d{2})-(\d{2}) (\d{2}):(\d{2})/.exec(text ?? "");
  return m ? new Date(+m[1], +m[2] - 1, +m[3], +m[4], +m[5]).getTime() : null;
}

/** 對應 ServerStatusFormatter.FormatRelativeTime */
function formatRelativeTime(timestampMs, nowMs) {
  const minutes = Math.max(0, nowMs - timestampMs) / 60_000;
  if (minutes < 1) return "剛剛";
  if (minutes < 60) return `${Math.floor(minutes)} 分鐘前`;
  const hours = minutes / 60;
  return hours < 24 ? `${Math.floor(hours)} 小時前` : `${Math.floor(hours / 24)} 天前`;
}

/** 對應 ServerStatusFormatter.FormatNextBackupCountdown（剩餘時間以示範小時換算） */
function formatNextBackupCountdown(remainingHours) {
  if (remainingHours <= 1 / 60) return "即將排程備份";
  if (remainingHours < 1) return `${Math.ceil(remainingHours * 60)} 分鐘後備份`;
  return `${Math.round(remainingHours)} 小時後備份`;
}
const FOCUSABLE_SELECTOR = 'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

/** 清單列鍵盤操作（對應主程式 ListItemInteraction）：Space 選取、Enter 執行、Delete 刪除、Shift+F10／選單鍵開啟右鍵選單；重繪後焦點回到選取列 */
function bindRowKeys(tr, tbody, { select, invoke = select, remove = null }) {
  tr.tabIndex = 0;
  tr.addEventListener("keydown", (e) => {
    if (e.target !== tr) return;
    let action = null;
    if (e.key === " ") action = select;
    else if (e.key === "Enter") action = invoke;
    else if (e.key === "Delete") action = remove;
    else if (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) {
      e.preventDefault();
      const r = tr.getBoundingClientRect();
      tr.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: r.left + 24, clientY: r.bottom }));
      return;
    }
    if (!action) return;
    e.preventDefault();
    select();
    tbody.querySelector('tr[aria-selected="true"]')?.focus();
    if (action !== select) action();
  });
}

/** 頁籤列套用 tablist／tab 語意與方向鍵切換 */
function initTabList(tabs, onActivate) {
  const list = tabs[0]?.parentElement;
  if (!list) return;
  list.setAttribute("role", "tablist");
  tabs.forEach((tab, idx) => {
    tab.setAttribute("role", "tab");
    tab.removeAttribute("aria-pressed");
    tab.addEventListener("keydown", (e) => {
      const step = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
      if (!step) return;
      e.preventDefault();
      const next = tabs[(idx + step + tabs.length) % tabs.length];
      next.focus();
      onActivate(next);
    });
  });
}

/** 同步頁籤選取狀態與可聚焦性 */
function syncTabs(tabs, active) {
  tabs.forEach((t) => {
    const on = t === active;
    t.className = `winui-btn ${on ? "winui-btn-accent" : ""}`;
    t.setAttribute("aria-selected", String(on));
    t.tabIndex = on ? 0 : -1;
  });
}

export function initWinUiSimulator() {
  const app = document.getElementById("winui-app");
  if (!app) return;

  const infoBarHost = document.getElementById("winui-infobar-host");
  const quickModalBtns = document.querySelectorAll("[data-sim-open-modal]");
  const navButtons = document.querySelectorAll(".winui-nav-btn[data-sim-nav]");
  const pages = document.querySelectorAll(".winui-page[data-sim-page]");

  const modalBackdrop = document.getElementById("winui-modal-backdrop");
  const modalDialog = document.getElementById("winui-modal-dialog");
  const modalTitle = document.getElementById("winui-modal-title");
  const modalBody = document.getElementById("winui-modal-body");
  const modalFooter = document.getElementById("winui-modal-footer");
  const modalClose = document.getElementById("winui-modal-close");
  const contextMenu = document.getElementById("winui-context-menu");
  const runningBadgeEl = document.getElementById("sim-running-badge");

  const state = createInitialState();

  function updateRunningBadge() {
    if (!runningBadgeEl) return;
    const count = state.servers.filter((s) => s.running).length;
    if (count > 0) {
      runningBadgeEl.textContent = String(count);
      runningBadgeEl.hidden = false;
    } else {
      runningBadgeEl.textContent = "";
      runningBadgeEl.hidden = true;
    }
  }

  function showInfoBar(title, message, level = "info") {
    if (!infoBarHost) return;
    const bar = document.createElement("div");
    bar.className = "winui-infobar";
    bar.dataset.level = level in INFOBAR_ICONS ? level : "info";
    bar.setAttribute("role", bar.dataset.level === "error" ? "alert" : "status");
    const el = (tag, className, text) => {
      const node = document.createElement(tag);
      node.className = className;
      node.textContent = text;
      return node;
    };
    const icon = el("strong", "winui-infobar-icon", INFOBAR_ICONS[bar.dataset.level]);
    icon.setAttribute("aria-hidden", "true");
    const body = document.createElement("div");
    const messageEl = el("div", "winui-sub-label u-text", message);
    messageEl.style.whiteSpace = "pre-line";
    body.append(el("div", "u-bold", title), messageEl);
    const close = el("button", "winui-infobar-close", "✕");
    close.type = "button";
    close.setAttribute("aria-label", "關閉通知");
    bar.append(icon, body, close);

    let timerId = null;
    const startTimer = () => {
      clearTimeout(timerId);
      timerId = setTimeout(() => bar.remove(), 4200);
    };
    const pauseTimer = () => {
      clearTimeout(timerId);
      timerId = null;
    };
    bar.addEventListener("mouseenter", pauseTimer);
    bar.addEventListener("focusin", pauseTimer);
    bar.addEventListener("mouseleave", () => {
      if (!bar.contains(document.activeElement)) startTimer();
    });
    bar.addEventListener("focusout", (e) => {
      if (!bar.contains(e.relatedTarget) && !bar.matches(":hover")) startTimer();
    });
    close.addEventListener("click", () => {
      pauseTimer();
      bar.remove();
    });
    infoBarHost.appendChild(bar);
    startTimer();
  }

  /** 對應主程式 Notify(message, [title], type)：未指定標題時使用預設標題 */
  function notify(message, level = "info", title = null) {
    showInfoBar(title ?? DEFAULT_NOTIFY_TITLES[level] ?? DEFAULT_NOTIFY_TITLES.info, message, level);
  }

  /** 對應 EnsureServerStopped：執行中時警告並回傳 false */
  function ensureServerStopped(srv, action) {
    if (!srv.running) return true;
    notify(`伺服器「${srv.name}」正在執行中，請先停止伺服器再${action}`, "warn");
    return false;
  }

  /** 於目前視窗內顯示確認區塊（不另開對話框，避免取代目前視窗）；回傳是否確認 */
  function showInlineConfirm(host, { title, message, primaryText = "是", closeText = "否", danger = false }) {
    return new Promise((resolve) => {
      host.replaceChildren();
      host.hidden = false;
      const head = Object.assign(document.createElement("div"), { className: "u-bold", textContent: title });
      const msg = Object.assign(document.createElement("div"), { textContent: message });
      msg.style.whiteSpace = "pre-line";
      const actions = Object.assign(document.createElement("div"), { className: "winui-input-row mt-1" });
      const finish = (result) => {
        host.hidden = true;
        host.replaceChildren();
        resolve(result);
      };
      const yesBtn = Object.assign(document.createElement("button"), { type: "button", className: `winui-btn ${danger ? "winui-btn-danger" : "winui-btn-accent"}`, textContent: primaryText });
      yesBtn.addEventListener("click", () => finish(true));
      const noBtn = Object.assign(document.createElement("button"), { type: "button", className: "winui-btn", textContent: closeText });
      noBtn.addEventListener("click", () => finish(false));
      actions.append(yesBtn, noBtn);
      host.append(head, msg, actions);
      (danger ? noBtn : yesBtn).focus();
    });
  }
  function getSelectedServer() {
    return state.servers.find((s) => s.id === state.selectedServerId) || null;
  }

  function ensureSelectedServerForModal(preferStopped = false) {
    if (getSelectedServer()) return getSelectedServer();
    if (state.servers.length === 0) return null;
    const picked = (preferStopped && state.servers.find((s) => !s.running)) || state.servers[0];
    state.selectedServerId = picked.id;
    return picked;
  }

  // 右鍵選單為 popover="auto"：原生處理點選外部與 Esc 關閉，並位於頂層
  function hideContextMenu() {
    if (contextMenu.matches(":popover-open")) contextMenu.hidePopover();
  }

  function showContextMenuAt(x, y, items) {
    contextMenu.replaceChildren(
      ...items.map((item) => {
        if (item.separator) {
          const sep = document.createElement("div");
          sep.setAttribute("role", "separator");
          Object.assign(sep.style, { blockSize: "1px", margin: "0.2rem 0.35rem", background: "var(--w-border)" });
          return sep;
        }
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = item.danger ? "winui-context-item is-danger" : "winui-context-item";
        btn.setAttribute("role", "menuitem");
        btn.textContent = item.label;
        btn.addEventListener("click", () => {
          hideContextMenu();
          item.onClick();
        });
        return btn;
      })
    );

    if (!contextMenu.matches(":popover-open")) contextMenu.showPopover();
    const menuRect = contextMenu.getBoundingClientRect();
    const left = Math.max(8, Math.min(x, window.innerWidth - menuRect.width - 8));
    const top = Math.max(8, Math.min(y, window.innerHeight - menuRect.height - 8));
    contextMenu.style.left = `${left}px`;
    contextMenu.style.top = `${top}px`;
    contextMenu.querySelector("button")?.focus();
  }

  if (contextMenu) {
    contextMenu.addEventListener("keydown", (e) => {
      const items = [...contextMenu.querySelectorAll('button[role="menuitem"]:not([disabled])')];
      if (items.length === 0) return;
      const idx = items.indexOf(document.activeElement);
      let nextIdx = -1;
      if (e.key === "ArrowDown") nextIdx = idx < 0 ? 0 : (idx + 1) % items.length;
      else if (e.key === "ArrowUp") nextIdx = idx <= 0 ? items.length - 1 : idx - 1;
      else if (e.key === "Home") nextIdx = 0;
      else if (e.key === "End") nextIdx = items.length - 1;
      if (nextIdx >= 0) {
        e.preventDefault();
        items[nextIdx].focus();
      }
    });
  }

  function switchPage(pageId) {
    closeModal();
    hideContextMenu();
    state.activePage = pageId;

    pages.forEach((p) => {
      p.hidden = p.dataset.simPage !== pageId;
    });
    navButtons.forEach((btn) => {
      if (btn.dataset.simNav === pageId) {
        btn.setAttribute("aria-current", "page");
      } else {
        btn.removeAttribute("aria-current");
      }
    });

    if (pageId === "manage") {
      renderServerTable();
      renderServerDetails();
    } else if (pageId === "mods") {
      syncModServerOptions();
      renderModsTable();
      renderOnlineModsPane();
    }
  }

  // 模擬視窗以非強制回應 <dialog> 呈現於模擬器內；開啟時背景設 inert，關閉後還原焦點
  const shell = app.querySelector(".winui-shell");

  function openModal({ title, size = "", locked = false, render }) {
    hideContextMenu();
    modalDialog.className = `winui-modal-dialog${size ? ` ${size}` : ""}`;
    modalTitle.textContent = title;
    modalBody.replaceChildren();
    modalFooter.replaceChildren();
    modalClose.disabled = locked;
    const previous = state.activeModal;
    const opener = previous ? previous.opener : document.activeElement;
    // 直接切換至另一個對話框時，先釋放前一個的計時器並結束其等待中的 Promise
    previous?.timers?.forEach(clearTimeout);
    previous?.onCleanup?.();
    state.activeModal = { locked, opener };
    shell.inert = true;
    modalBackdrop.hidden = false;
    if (!modalDialog.open) modalDialog.show();
    const focusedBeforeRender = document.activeElement;
    render({ body: modalBody, footer: modalFooter, setTitle: (t) => (modalTitle.textContent = t) });
    // render 已自行指定焦點（如危險操作聚焦取消）時保留
    if (document.activeElement === focusedBeforeRender || !modalDialog.contains(document.activeElement)) {
      const firstFocusable = [...modalDialog.querySelectorAll(FOCUSABLE_SELECTOR)].find((el) => el !== modalClose) ?? modalClose;
      firstFocusable.focus();
    }
  }

  // 非強制回應 <dialog> 不會困住焦點，自行讓 Tab 在對話框內循環
  modalDialog.addEventListener("keydown", (e) => {
    if (e.key !== "Tab") return;
    const focusables = [...modalDialog.querySelectorAll(FOCUSABLE_SELECTOR)].filter((el) => el.offsetParent !== null);
    if (focusables.length === 0) return;
    const first = focusables[0];
    const last = focusables[focusables.length - 1];
    if (e.shiftKey && document.activeElement === first) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && document.activeElement === last) {
      e.preventDefault();
      first.focus();
    }
  });

  function closeModal() {
    const active = state.activeModal;
    if (!active) return;
    active.timers?.forEach(clearTimeout);
    active.onCleanup?.();
    state.activeModal = null;
    modalDialog.close();
    modalBackdrop.hidden = true;
    shell.inert = false;
    modalBody.replaceChildren();
    modalFooter.replaceChildren();
    if (active.opener?.isConnected) active.opener.focus();
  }

  modalClose.addEventListener("click", () => {
    if (state.activeModal && !state.activeModal.locked) closeModal();
  });

  modalBackdrop.addEventListener("click", (e) => {
    if (e.target === modalBackdrop && state.activeModal && !state.activeModal.locked) closeModal();
  });

  /** 於目前對話框排程計時器，關閉對話框時自動取消 */
  function modalTimeout(callback, ms) {
    const active = state.activeModal;
    const id = setTimeout(() => {
      if (state.activeModal === active) callback();
    }, ms);
    if (active) (active.timers ??= []).push(id);
    return id;
  }

  function showConfirmDialog({ title, message, primaryText = "確定", primaryDanger = false, secondaryText = null, closeText = "取消" }) {
    return new Promise((resolve) => {
      openModal({
        title,
        render({ body, footer }) {
          // ✕、Esc、遮罩或切換頁面關閉時視同取消，避免 Promise 懸掛
          state.activeModal.onCleanup = () => resolve(null);
          const p = document.createElement("p");
          p.style.whiteSpace = "pre-line";
          p.style.fontSize = "0.9rem";
          p.textContent = message;
          body.appendChild(p);

          const spacer = document.createElement("span");
          footer.appendChild(spacer);

          const btnGroup = document.createElement("div");
          btnGroup.className = "winui-input-row";

          const okBtn = document.createElement("button");
          okBtn.type = "button";
          okBtn.className = `winui-btn ${primaryDanger ? "winui-btn-danger" : "winui-btn-accent"}`;
          okBtn.textContent = primaryText;
          okBtn.addEventListener("click", () => {
            resolve(true);
            closeModal();
          });
          btnGroup.appendChild(okBtn);

          if (secondaryText) {
            const secBtn = document.createElement("button");
            secBtn.type = "button";
            secBtn.className = "winui-btn";
            secBtn.textContent = secondaryText;
            secBtn.addEventListener("click", () => {
              resolve(false);
              closeModal();
            });
            btnGroup.appendChild(secBtn);
          }

          if (closeText) {
            const cancelBtn = document.createElement("button");
            cancelBtn.type = "button";
            cancelBtn.className = "winui-btn";
            cancelBtn.textContent = closeText;
            cancelBtn.addEventListener("click", () => closeModal());
            btnGroup.appendChild(cancelBtn);
          }
          footer.appendChild(btnGroup);
          // 危險操作預設焦點落在取消，與主程式一致
          if (primaryDanger) (btnGroup.lastElementChild ?? okBtn).focus();
        }
      });
    });
  }

  // =====================================================
  // Page 1: CreateServerView
  // =====================================================
  const createNameEl = document.getElementById("sim-name");
  const createJavaEl = document.getElementById("sim-java");
  const createJavaStatusEl = document.getElementById("sim-java-status");
  const createLoaderEl = document.getElementById("sim-loader");
  const createLoaderVerEl = document.getElementById("sim-loader-ver");
  const reloadLoaderVerBtn = document.getElementById("sim-reload-loader-ver");
  const createMcVerEl = document.getElementById("sim-mc-ver");
  const reloadMcVerBtn = document.getElementById("sim-reload-mc-ver");
  const minMemEl = document.getElementById("sim-min-mem");
  const maxMemEl = document.getElementById("sim-max-mem");
  const memWarnEl = document.getElementById("sim-mem-warning");
  const jvmSummaryEl = document.getElementById("sim-jvm-summary");
  const createStatusEl = document.getElementById("sim-create-status");
  const resetCreateBtn = document.getElementById("sim-reset-create");
  const submitCreateBtn = document.getElementById("sim-submit-create");

  function getRequiredJavaMajor(mcVer) {
    return MC_JAVA_MAP[mcVer] || 21;
  }

  function findCompatibleJava(reqMajor) {
    const customPath = createJavaEl?.value.trim() || "";
    if (customPath) {
      const matched = state.installedJavas.find((j) => j.path.toLowerCase() === customPath.toLowerCase());
      if (matched) return matched.major === reqMajor ? matched : null;
      return { path: customPath, major: reqMajor, custom: true };
    }
    return state.installedJavas.find((j) => j.major === reqMajor) || null;
  }

  function updateCreateJavaStatus() {
    if (!createJavaStatusEl) return;
    const mcVer = createMcVerEl ? createMcVerEl.value : "1.21.4";
    const reqMajor = getRequiredJavaMajor(mcVer);
    const matched = findCompatibleJava(reqMajor);
    if (matched) {
      createJavaStatusEl.className = "winui-java-ok winui-text-xs";
      createJavaStatusEl.textContent = matched.custom
        ? `需要 Java ${reqMajor}（已指定自訂 Java 路徑）`
        : `需要 Java ${reqMajor}（本機 64 位元已就緒：${matched.detailedVersion || `Java ${reqMajor}`}）`;
    } else {
      const customPath = createJavaEl?.value.trim() || "";
      createJavaStatusEl.className = "winui-java-missing winui-text-xs";
      createJavaStatusEl.textContent = customPath
        ? `需要 Java ${reqMajor}（目前指定的 Java 版本不符，請至「管理 Java」切換或安裝）`
        : `需要 Java ${reqMajor}（本機缺少相容 64 位元 Java，請點選「管理 Java」安裝）`;
    }
  }

  function syncCreateFormState() {
    const loader = createLoaderEl ? createLoaderEl.value : "Paper";
    const mcVer = createMcVerEl ? createMcVerEl.value : "1.21.4";
    const versions = LOADER_VERSIONS[loader] || ["最新穩定版"];

    if (createLoaderVerEl) {
      const prev = createLoaderVerEl.value;
      createLoaderVerEl.replaceChildren();
      versions.forEach((v) => {
        const opt = document.createElement("option");
        opt.value = v;
        opt.textContent = v;
        createLoaderVerEl.appendChild(opt);
      });
      if (versions.includes(prev)) {
        createLoaderVerEl.value = prev;
      }
      // 真實行為：僅 Forge 與 NeoForge 可手動挑選載入器版本
      const isLoaderVerEnabled = loader === "Forge" || loader === "NeoForge";
      createLoaderVerEl.disabled = !isLoaderVerEnabled;
    }

    if (reloadMcVerBtn) {
      // 真實行為：IsMinecraftVersionReloadEnabled = !IsPaperSelected
      reloadMcVerBtn.disabled = loader === "Paper";
    }

    if (createNameEl && !state.createNameManuallyEdited) {
      createNameEl.value = `${loader} ${mcVer}`;
    }

    syncJvmSummary();
    validateCreateMemory();
    updateCreateJavaStatus();
  }

  function syncJvmSummary() {
    if (!jvmSummaryEl) return;
    const mcVer = createMcVerEl ? createMcVerEl.value : "1.21.4";
    const major = getRequiredJavaMajor(mcVer);
    const presets = major >= 21 ? JVM_PRESETS_ZGC : JVM_PRESETS_G1;
    const count = state.customJvmArgs !== null ? state.customJvmArgs.length : presets.length;
    jvmSummaryEl.textContent = `已套用 ${count} 個 JVM 參數`;
  }

  function validateCreateMemory() {
    if (!minMemEl || !maxMemEl || !memWarnEl) return true;
    const minRaw = minMemEl.value.trim();
    const maxRaw = maxMemEl.value.trim();
    const isIntMax = /^\d+$/.test(maxRaw);
    const maxVal = isIntMax ? Number.parseInt(maxRaw, 10) : NaN;
    const isIntMin = minRaw === "" || /^\d+$/.test(minRaw);
    const minVal = minRaw === "" ? null : (isIntMin ? Number.parseInt(minRaw, 10) : NaN);
    const halfSystemMb = Math.floor(SYSTEM_MEMORY_MB / 2);

    let msg = "";
    let isError = false;
    if (!isIntMax || maxVal <= 0) {
      msg = "警告：最大記憶體必須為大於 0 的整數 (MB)";
      isError = true;
    } else if (minVal !== null && (!isIntMin || minVal <= 0)) {
      msg = "警告：最小記憶體必須為大於 0 的整數 (MB)";
      isError = true;
    } else if (minVal !== null && minVal > maxVal) {
      msg = "警告：最小記憶體不可大於最大記憶體";
      isError = true;
    } else if (SYSTEM_MEMORY_MB > 0 && maxVal > SYSTEM_MEMORY_MB) {
      msg = `警告：設定記憶體超過系統總記憶體 (${SYSTEM_MEMORY_MB} MB)`;
      isError = true;
    } else if (SYSTEM_MEMORY_MB > 0 && maxVal > halfSystemMb) {
      msg = `警告：設定記憶體超過系統記憶體的一半 (${halfSystemMb} MB)`;
      isError = false;
    }

    memWarnEl.textContent = msg;
    memWarnEl.hidden = msg === "";
    memWarnEl.style.color = isError ? "var(--danger-fg)" : "var(--warning-fg)";
    return !isError;
  }

  if (createNameEl) {
    createNameEl.addEventListener("input", () => {
      state.createNameManuallyEdited = createNameEl.value.trim().length > 0;
    });
  }
  if (createJavaEl) {
    createJavaEl.addEventListener("input", updateCreateJavaStatus);
  }
  if (createLoaderEl) {
    createLoaderEl.addEventListener("change", syncCreateFormState);
  }
  if (createMcVerEl) {
    createMcVerEl.addEventListener("change", syncCreateFormState);
  }
  if (minMemEl) minMemEl.addEventListener("input", validateCreateMemory);
  if (maxMemEl) maxMemEl.addEventListener("input", validateCreateMemory);
  document.querySelectorAll("[data-sim-mem-preset]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const mb = Number.parseInt(btn.dataset.simMemPreset, 10);
      if (Number.isNaN(mb) || !maxMemEl) return;
      maxMemEl.value = String(mb);
      validateCreateMemory();
    });
  });

  if (reloadLoaderVerBtn) {
    reloadLoaderVerBtn.addEventListener("click", () => {
      const loader = createLoaderEl ? createLoaderEl.value : "Paper";
      if (createStatusEl) createStatusEl.textContent = `已重新整理 ${loader} 版本清單`;
      showInfoBar("已重新整理載入器版本", `從官方中繼資料更新 ${loader} 可用版本清單。`, "info");
    });
  }

  if (reloadMcVerBtn) {
    reloadMcVerBtn.addEventListener("click", () => {
      if (createStatusEl) createStatusEl.textContent = "已重新載入 Mojang 官方版本目錄";
    });
  }

  if (resetCreateBtn) {
    resetCreateBtn.addEventListener("click", async () => {
      const ok = await showConfirmDialog({
        title: "確認重設表單",
        message: "確定要重設建立伺服器表單的所有欄位內容嗎？",
        primaryText: "確定"
      });
      if (!ok) return;
      state.createNameManuallyEdited = false;
      state.customJvmArgs = null;
      if (createLoaderEl) createLoaderEl.value = "Paper";
      if (createMcVerEl) createMcVerEl.value = "1.21.4";
      if (createJavaEl) createJavaEl.value = "";
      if (minMemEl) minMemEl.value = "1024";
      if (maxMemEl) maxMemEl.value = "2048";
      syncCreateFormState();
      showInfoBar("表單已重設", "已還原為預設 Paper 建立設定。", "info");
    });
  }

  if (submitCreateBtn) {
    submitCreateBtn.addEventListener("click", async () => {
      const name = (createNameEl?.value || "").trim();
      if (!name) {
        showInfoBar("驗證失敗", "伺服器名稱不能為空。", "warn");
        return;
      }
      if (state.servers.some((s) => s.name.toLowerCase() === name.toLowerCase())) {
        showInfoBar("名稱重複", `伺服器「${name}」已存在於清單中。`, "warn");
        return;
      }
      if (!validateCreateMemory()) {
        showInfoBar("記憶體設定無效", memWarnEl?.textContent || "請檢查記憶體設定。", "warn");
        return;
      }

      const loader = createLoaderEl ? createLoaderEl.value : "Paper";
      const mcVer = createMcVerEl ? createMcVerEl.value : "1.21.4";
      const reqMajor = getRequiredJavaMajor(mcVer);
      if (!findCompatibleJava(reqMajor)) {
        updateCreateJavaStatus();
        const openJava = await showConfirmDialog({
          title: "缺少相容的 Java 環境",
          message: `Minecraft ${mcVer} 需要 Java ${reqMajor}（64 位元），目前本機尚未就緒或指定的 Java 版本不相容。\n\n請先透過「管理 Java」安裝或選擇相容的 java.exe 後再建立伺服器。`,
          primaryText: "開啟管理 Java",
          closeText: "取消"
        });
        if (openJava) openManageJavaDialog();
        return;
      }
      const minMem = minMemEl?.value.trim() ? Number.parseInt(minMemEl.value, 10) : null;
      const maxMem = Number.parseInt(maxMemEl?.value || "2048", 10);

      openModal({
        title: `建立與初始化伺服器 — ${name}`,
        locked: true,
        render({ body, footer }) {
          const p = document.createElement("div");
          p.style.fontSize = "0.88rem";
          p.textContent = `步驟 1/2：正在驗證 Java ${reqMajor} 與下載 ${loader} ${mcVer} 核心檔...`;
          const track = document.createElement("div");
          track.className = "winui-progress-track";
          const fill = document.createElement("div");
          fill.className = "winui-progress-fill";
          fill.style.inlineSize = "35%";
          track.appendChild(fill);
          body.append(p, track);

          modalTimeout(() => {
            fill.style.inlineSize = "75%";
            p.textContent = "步驟 2/2：寫入統一啟動腳本 start_server.bat、同意 eula.txt 並產生 server.properties...";
          }, 420);

          modalTimeout(() => {
            const newServer = {
              id: name,
              name,
              version: mcVer,
              loader,
              loaderVersion: loader === "Paper" ? UPGRADE_LOADER_VERSIONS.Paper[0] : createLoaderVerEl?.value || "",
              javaPath: createJavaEl?.value.trim() || "",
              backupIntervalHours: 0,
              running: false,
              ready: false,
              sizeBytes: 62400000,
              size: "59.5 MB",
              created: nowDateTimeStr(),
              modified: nowDateTimeStr(),
              backupPath: "",
              relPath: name,
              minMem,
              maxMem,
              javaMajor: reqMajor,
              uptimeSec: 0,
              ramUsage: "-",
              backups: [],
              onlinePlayers: [],
              consoleLogs: [`[${nowTimeStr()}] [系統] 已完成 ${loader} ${mcVer} 初始化並同意 eula.txt。`],
              cmdHistory: [],
              properties: DEFAULT_PROPERTIES.map((prop) => ({ ...prop })),
              usercache: [],
              ops: [],
              whitelist: [],
              bannedPlayers: [],
              bannedIps: []
            };
            state.servers.push(newServer);
            if (!state.modsByServer[name]) {
              state.modsByServer[name] = [];
            }
            state.selectedServerId = name;
            state.createNameManuallyEdited = false;
            state.customJvmArgs = null;
            updateRunningBadge();
            closeModal();
            switchPage("manage");
            showInfoBar("建立伺服器完成", `已建立「${name} (${loader} ${mcVer})」並選取於管理清單。`, "success");
          }, 900);
        }
      });
    });
  }

  function applyCreateJavaPath(path) {
    if (createJavaEl) createJavaEl.value = path;
    updateCreateJavaStatus();
    showInfoBar("已套用 Java 路徑", path, "success");
  }

  /** 對應 ManageJavaViewModel.BuildUpgradeConfirmationMessage */
  function buildJavaUpgradeConfirmation(baseMessage) {
    return state.servers.some((s) => s.running)
      ? `【警告】目前有 Minecraft 伺服器正在執行中，升級 Java 可能因檔案鎖定而失敗，建議先停止所有伺服器再更新。\n\n${baseMessage}`
      : baseMessage;
  }

  /** 管理 Java 視窗；伺服器模式時以該伺服器的 Minecraft 版本計算需求，套用時呼叫 onApply */
  function openManageJavaDialog({ mcVer = createMcVerEl?.value || "1.21.4", currentPath = createJavaEl?.value || "", onApply = applyCreateJavaPath } = {}) {
    const reqMajor = getRequiredJavaMajor(mcVer);
    const preferred = state.installedJavas.findIndex((j) => currentPath && j.path.toLowerCase() === currentPath.toLowerCase());
    let selectedJavaIdx = preferred >= 0 ? preferred : Math.max(0, state.installedJavas.findIndex((j) => j.major === reqMajor));
    // 每次開啟視窗重新檢查（對應新的 ViewModel），路徑 → 更新狀態
    const updateInfo = new Map();
    let busy = false;
    const wingetMajors = [...new Set([reqMajor, 25, 21, 17, 11, 8])].sort((a, b) => b - a);

    openModal({
      title: "管理 Java 環境",
      size: "is-wide",
      render({ body, footer }) {
        const wingetOpts = wingetMajors
          .map((m) => `<option value="${m}"${m === reqMajor ? " selected" : ""}>Java ${m}</option>`)
          .join("");
        body.innerHTML = `
          <div class="winui-card winui-setting-row">
            <div>
              <div class="u-bold">目前 Minecraft 版本：${escHtml(mcVer)} · 指定 Java 需求：Java ${reqMajor}</div>
              <div class="winui-sub-label">過濾 Windows javapath shim 並檢查 PE 標頭 64 位元執行檔</div>
            </div>
            <div class="winui-actions-wrap">
              <button type="button" class="winui-btn" id="dlg-java-browse">手動瀏覽...</button>
              <button type="button" class="winui-btn" id="dlg-java-refresh">重新整理</button>
              <button type="button" class="winui-btn" id="dlg-java-check">檢查更新</button>
              <button type="button" class="winui-btn" id="dlg-java-upgrade">更新所選 Java</button>
              <button type="button" class="winui-btn" id="dlg-java-autodetect">自動偵測配對</button>
              <select id="dlg-java-winget-major" class="winui-select winui-max-w-100 u-flex-none" aria-label="winget 安裝 Java 版本">${wingetOpts}</select>
              <button type="button" class="winui-btn" id="dlg-java-install">winget 安裝 Java ${reqMajor}</button>
            </div>
          </div>
          <div id="dlg-java-confirm" class="winui-form-warning" hidden></div>
          <div class="winui-table-scroll">
            <table class="winui-table">
              <thead>
                <tr><th scope="col">主要版本</th><th scope="col">詳細版本</th><th scope="col">發行廠商</th><th scope="col">相容狀態</th><th scope="col">新版本</th><th scope="col">執行檔路徑</th></tr>
              </thead>
              <tbody id="dlg-java-tbody"></tbody>
            </table>
          </div>
          <div id="dlg-java-status" class="winui-sub-label" aria-live="polite"></div>`;

        const tbody = body.querySelector("#dlg-java-tbody");
        const statusEl = body.querySelector("#dlg-java-status");
        const confirmEl = body.querySelector("#dlg-java-confirm");
        const browseBtn = body.querySelector("#dlg-java-browse");
        const refreshBtn = body.querySelector("#dlg-java-refresh");
        const checkBtn = body.querySelector("#dlg-java-check");
        const upgradeBtn = body.querySelector("#dlg-java-upgrade");
        const autoBtn = body.querySelector("#dlg-java-autodetect");
        const wingetMajorSel = body.querySelector("#dlg-java-winget-major");
        const installBtn = body.querySelector("#dlg-java-install");
        const wait = (ms) => new Promise((resolve) => modalTimeout(resolve, ms));
        const setStatus = (text) => {
          statusEl.textContent = text;
        };

        wingetMajorSel.addEventListener("change", () => {
          installBtn.textContent = `winget 安裝 Java ${wingetMajorSel.value}`;
        });

        function syncButtons() {
          const selected = state.installedJavas[selectedJavaIdx];
          [browseBtn, refreshBtn, checkBtn, autoBtn, installBtn].forEach((b) => {
            b.disabled = busy;
          });
          wingetMajorSel.disabled = busy;
          upgradeBtn.disabled = busy || !(selected && updateInfo.get(selected.path)?.hasUpdate);
        }

        function syncJavaRowSelection() {
          [...tbody.children].forEach((row, i) => {
            row.setAttribute("aria-selected", i === selectedJavaIdx ? "true" : "false");
          });
          syncButtons();
        }

        function renderRows() {
          tbody.replaceChildren();
          state.installedJavas.forEach((j, idx) => {
            const isMatch = j.major === reqMajor;
            const tr = document.createElement("tr");
            tr.setAttribute("aria-selected", idx === selectedJavaIdx ? "true" : "false");
            tr.innerHTML = `<td>Java ${j.major}</td><td>${escHtml(j.detailedVersion || "-")}</td><td>${escHtml(j.vendor)}</td>
              <td class="${isMatch ? "status-running" : ""}">${isMatch ? "符合需求" : `不符需求（需要 Java ${reqMajor}）`}</td>
              <td>${escHtml(updateInfo.get(j.path)?.text ?? "尚未檢查")}</td>
              <td class="winui-td-ellipsis" title="${escHtml(j.path)}"><code>${escHtml(j.path)}</code></td>`;
            const selectJava = () => {
              selectedJavaIdx = idx;
              syncJavaRowSelection();
            };
            tr.addEventListener("click", selectJava);
            bindRowKeys(tr, tbody, { select: selectJava, invoke: () => tr.dispatchEvent(new MouseEvent("dblclick")) });
            tr.addEventListener("dblclick", () => {
              closeModal();
              onApply(j.path);
            });
            tbody.appendChild(tr);
          });
          syncButtons();
        }
        renderRows();

        async function runBusy(work) {
          busy = true;
          syncButtons();
          try {
            await work();
          } finally {
            busy = false;
            renderRows();
          }
        }

        /** 對應 ExecuteWingetUpgradesAsync */
        async function executeUpgrades(targets) {
          for (const j of targets) {
            setStatus(`正在透過 winget 升級 ${j.wingetId}，請在 UAC 提示時允許...`);
            await wait(700);
            j.detailedVersion = j.available;
            j.available = null;
          }
          setStatus("正在重新整理本機 Java 清單...");
          await wait(300);
          updateInfo.clear();
          updateCreateJavaStatus();
          setStatus(`已完成 ${targets.length} 個 Java 套件升級並重新整理清單`);
          notify(`已完成 ${targets.length} 個 Java 套件升級，清單已更新。`, "success", "Java 升級完成");
        }

        browseBtn.addEventListener("click", () => {
          const targetMajor = Number.parseInt(wingetMajorSel.value, 10) || reqMajor;
          const customPath = `C:\\Program Files\\BellSoft\\LibericaJDK-${targetMajor}\\bin\\java.exe`;
          const existing = state.installedJavas.findIndex((j) => j.path.toLowerCase() === customPath.toLowerCase());
          if (existing >= 0) {
            selectedJavaIdx = existing;
          } else {
            state.installedJavas.push({
              major: targetMajor,
              detailedVersion: `${targetMajor}.0.2`,
              vendor: "BellSoft Liberica (手動)",
              path: customPath,
              wingetId: null,
              available: null
            });
            selectedJavaIdx = state.installedJavas.length - 1;
          }
          renderRows();
          updateCreateJavaStatus();
          setStatus(`已手動選取 64 位元 Java 執行檔：${customPath}`);
        });

        refreshBtn.addEventListener("click", () => runBusy(async () => {
          setStatus("正在重新掃描本機 Java 環境...");
          await wait(300);
          updateInfo.clear();
          updateCreateJavaStatus();
          setStatus(`已重新整理本機清單，共偵測 ${state.installedJavas.length} 個 Java 環境`);
        }));

        checkBtn.addEventListener("click", () => runBusy(async () => {
          if (state.installedJavas.length === 0) {
            setStatus("目前清單中沒有可檢查更新的 Java");
            return;
          }
          setStatus("正在透過 winget 檢查 Java 更新...");
          await wait(600);
          state.installedJavas.forEach((j) => {
            if (!j.wingetId) updateInfo.set(j.path, { text: "非 winget 管理", hasUpdate: false });
            else if (j.available) updateInfo.set(j.path, { text: `有新版本 (${j.available})`, hasUpdate: true });
            else updateInfo.set(j.path, { text: "已是最新", hasUpdate: false });
          });
          renderRows();
          busy = true;
          syncButtons();
          const updatable = state.installedJavas.filter((j) => updateInfo.get(j.path)?.hasUpdate);
          if (updatable.length === 0) {
            setStatus("檢查完成，所有由 winget 管理的 Java 皆為最新版本");
            return;
          }
          setStatus(`檢查完成，發現 ${updatable.length} 個可更新的 Java 套件`);
          const lines = updatable.map((u) => `• Java ${u.major}（${u.vendor}）：${u.detailedVersion} ➔ ${u.available}（${u.wingetId}）`).join("\n");
          const ok = await showInlineConfirm(confirmEl, {
            title: "發現 Java 可用更新",
            message: buildJavaUpgradeConfirmation(`偵測到以下 ${updatable.length} 個可透過 winget 升級的 Java 套件：\n\n${lines}\n\n是否立即透過 winget 全部升級？`)
          });
          if (ok) await executeUpgrades(updatable);
        }));

        upgradeBtn.addEventListener("click", () => runBusy(async () => {
          const selected = state.installedJavas[selectedJavaIdx];
          if (!selected || !updateInfo.get(selected.path)?.hasUpdate) return;
          const ok = await showInlineConfirm(confirmEl, {
            title: "確認升級 Java",
            message: buildJavaUpgradeConfirmation(`即將透過 winget 升級所選 Java：\n\n• Java ${selected.major}（${selected.vendor}）：${selected.detailedVersion} ➔ ${selected.available}\n• 套件識別碼：${selected.wingetId}\n\n是否立即執行升級？`)
          });
          if (ok) await executeUpgrades([selected]);
        }));

        autoBtn.addEventListener("click", () => runBusy(async () => {
          setStatus("正在自動尋找最符合的 Java...");
          await wait(300);
          const found = state.installedJavas.findIndex((j) => j.major === reqMajor);
          if (found >= 0) selectedJavaIdx = found;
          setStatus(found >= 0 ? `已配對最佳版本：Java ${reqMajor}` : "本機尚未安裝符合需求的 Java 版本");
        }));

        installBtn.addEventListener("click", () => runBusy(async () => {
          const targetMajor = Number.parseInt(wingetMajorSel.value, 10) || reqMajor;
          setStatus("正在檢查本機 Java 候選版本...");
          await wait(300);
          const existing = state.installedJavas.findIndex((j) => j.major === targetMajor);
          if (existing >= 0) {
            selectedJavaIdx = existing;
            setStatus(`本機已有可使用的 Java ${targetMajor}，已自動選取：${state.installedJavas[existing].path}`);
            return;
          }
          setStatus(`正在透過 winget 安裝 Java ${targetMajor}，請在 UAC 提示時允許...`);
          await wait(800);
          state.installedJavas.push({
            major: targetMajor,
            detailedVersion: `${targetMajor}.0.1`,
            vendor: "Eclipse Adoptium",
            path: `C:\\Program Files\\Eclipse Adoptium\\jdk-${targetMajor}.0.1\\bin\\java.exe`,
            wingetId: `EclipseAdoptium.Temurin.${targetMajor}.JDK`,
            available: null
          });
          selectedJavaIdx = state.installedJavas.length - 1;
          updateCreateJavaStatus();
          setStatus(`成功安裝並選取 Java ${targetMajor}`);
        }));

        const left = document.createElement("span");
        left.className = "winui-sub-label";
        left.textContent = "按兩下列或點「套用選定 Java」套用路徑";
        const right = document.createElement("div");
        right.className = "winui-input-row";
        const cancelBtn = document.createElement("button");
        cancelBtn.type = "button";
        cancelBtn.className = "winui-btn";
        cancelBtn.textContent = "取消";
        cancelBtn.addEventListener("click", closeModal);
        const applyBtn = document.createElement("button");
        applyBtn.type = "button";
        applyBtn.className = "winui-btn winui-btn-accent";
        applyBtn.textContent = "套用選定 Java";
        applyBtn.addEventListener("click", () => {
          const chosen = state.installedJavas[selectedJavaIdx];
          if (!chosen) {
            setStatus("請先從清單選取一個 Java 版本");
            return;
          }
          closeModal();
          onApply(chosen.path);
        });
        right.append(applyBtn, cancelBtn);
        footer.append(left, right);
      }
    });
  }

  /** 對應 ManageServerViewModel.ChangeServerJavaAsync */
  function handleChangeServerJava(srv) {
    if (!ensureServerStopped(srv, "變更 Java 環境")) return;
    openManageJavaDialog({
      mcVer: srv.version,
      currentPath: srv.javaPath,
      onApply: (path) => {
        if (!ensureServerStopped(srv, "變更 Java 環境")) return;
        srv.javaPath = path;
        notify(`已更新伺服器「${srv.name}」Java 環境`, "success");
      }
    });
  }

  /** 對應 ManageServerViewModel.ResetServerJavaAsync */
  function handleResetServerJava(srv) {
    if (!ensureServerStopped(srv, "還原自動偵測 Java")) return;
    srv.javaPath = "";
    notify(`已將伺服器「${srv.name}」還原為自動偵測 Java 環境`, "success");
  }

  /** 對應 ServerUpgradePolicy.ValidateUpgradeTarget */
  function validateUpgradeTarget(srv, targetMc, targetLoader) {
    if (!targetMc) return "請選擇目標 Minecraft 版本";
    const cmp = naturalCompare(targetMc, srv.version);
    if (cmp < 0) return `不支援將 Minecraft 從 ${srv.version} 降版至 ${targetMc}`;
    if (srv.loader === "Vanilla") return cmp === 0 ? `伺服器已是 Minecraft ${srv.version}，請選擇較新的版本` : null;
    if (!targetLoader) return `請選擇目標 ${srv.loader} 載入器版本`;
    if (cmp === 0) {
      if (targetLoader.toLowerCase() === String(srv.loaderVersion ?? "").toLowerCase()) {
        return `伺服器已是 ${srv.loader} ${srv.loaderVersion}，請選擇較新的版本`;
      }
      if (srv.loaderVersion && naturalCompare(targetLoader, srv.loaderVersion) < 0) {
        return `不支援將 ${srv.loader} 從 ${srv.loaderVersion} 降版至 ${targetLoader}`;
      }
    }
    return null;
  }

  /** 對應 ManageServerViewModel.UpgradeServerAsync */
  async function handleUpgradeServer(srv) {
    if (!ensureServerStopped(srv, "升級核心")) return;
    if (!srv.backupPath) {
      notify("升級核心前必須先建立安全備份，請先設定外部備份資料夾", "warn", "請先設定備份路徑");
      await handleBackupSettings(srv);
      if (!srv.backupPath) return;
    }
    if (!(await openUpgradeServerDialog(srv))) return;
    renderServerTable();
    renderServerDetails();
    notify(`伺服器「${srv.name}」核心升級完成`, "success");
    if (srv.loader === "Vanilla") return;
    const go = await showConfirmDialog({
      title: "前往檢查模組／外掛更新",
      message: `伺服器「${srv.name}」核心升級已完成。\n\n建議前往「模組／外掛」頁面檢查與更新相容版本，是否立即前往？`,
      primaryText: "是",
      closeText: "否"
    });
    if (!go) return;
    switchPage("mods");
    if (modsServerSelect && getModCapableServers().includes(srv)) {
      modsServerSelect.value = srv.name;
      syncModTerms();
      renderModsTable();
      renderOnlineModsPane();
    }
  }

  /** 升級核心視窗（對應 UpgradeServerWindow／UpgradeServerViewModel）；回傳是否升級成功 */
  function openUpgradeServerDialog(srv) {
    return new Promise((resolve) => {
      openModal({
        title: "升級伺服器核心",
        render({ body, footer }) {
          state.activeModal.onCleanup = () => resolve(false);
          const hasLoaderSelector = srv.loader !== "Vanilla";
          const mcVersions = UPGRADE_MC_VERSIONS.filter((v) => naturalCompare(v, srv.version) >= 0);
          const loaderVersions = UPGRADE_LOADER_VERSIONS[srv.loader] ?? [];
          const optionsHtml = (list) => list.map((v) => `<option value="${escHtml(v)}">${escHtml(v)}</option>`).join("");
          body.innerHTML = `
            <div class="u-bold">${escHtml(`${srv.name}（目前：Minecraft ${srv.version} ／ ${srv.loader} ${srv.loaderVersion}）`)}</div>
            <div class="winui-card u-flex u-dir-col u-gap-lg">
              <div>
                <label class="winui-label" for="dlg-upg-mc">目標 Minecraft 版本（僅列出大於或等於目前版本）：</label>
                <select id="dlg-upg-mc" class="winui-select mt-1">${optionsHtml(mcVersions)}</select>
              </div>
              <div${hasLoaderSelector ? "" : " hidden"}>
                <label class="winui-label" for="dlg-upg-loader">目標載入器版本：</label>
                <select id="dlg-upg-loader" class="winui-select mt-1">${optionsHtml(loaderVersions)}</select>
              </div>
              <div id="dlg-upg-java" class="winui-sub-label"></div>
            </div>
            <div id="dlg-upg-progress" hidden>
              <div class="winui-progress-track" role="progressbar" aria-label="核心升級進度" aria-valuemin="0" aria-valuemax="100"><div class="winui-progress-fill"></div></div>
              <div id="dlg-upg-status" class="winui-sub-label" aria-live="polite"></div>
            </div>
            <div id="dlg-upg-confirm" class="winui-form-warning" hidden></div>
            <div id="dlg-upg-err" class="winui-form-warning" hidden></div>`;

          const mcSel = body.querySelector("#dlg-upg-mc");
          const loaderSel = body.querySelector("#dlg-upg-loader");
          const javaEl = body.querySelector("#dlg-upg-java");
          const progressWrap = body.querySelector("#dlg-upg-progress");
          const track = progressWrap.querySelector(".winui-progress-track");
          const fill = progressWrap.querySelector(".winui-progress-fill");
          const statusEl = body.querySelector("#dlg-upg-status");
          const confirmEl = body.querySelector("#dlg-upg-confirm");
          const errEl = body.querySelector("#dlg-upg-err");
          let upgrading = false;
          let cancelled = false;

          const showError = (text) => {
            errEl.textContent = text;
            errEl.hidden = !text;
          };
          if (mcVersions.length === 0) showError("找不到大於或等於目前版本的目標版本");

          /** 對應 RefreshJavaRequirementAsync 的三種提示 */
          function refreshJavaHint() {
            const target = mcSel.value;
            if (!target) {
              javaEl.textContent = "";
              return;
            }
            const req = getRequiredJavaMajor(target);
            const hasMatching = state.installedJavas.some((j) => j.major === req);
            const custom = srv.javaPath ? state.installedJavas.find((j) => j.path.toLowerCase() === srv.javaPath.toLowerCase()) : null;
            const customMismatch = Boolean(srv.javaPath) && (!custom || custom.major !== req);
            javaEl.textContent = !hasMatching
              ? `需要 Java ${req}（本機尚未安裝，請先至「管理 Java」安裝）`
              : customMismatch
                ? `需要 Java ${req}（此伺服器目前指定了其他 Java 版本，升級後可於「變更 Java 環境」切換或還原自動偵測）`
                : `需要 Java ${req}（本機已就緒）`;
          }
          mcSel.addEventListener("change", () => {
            showError("");
            refreshJavaHint();
          });
          loaderSel.addEventListener("change", () => showError(""));
          refreshJavaHint();

          const startBtn = document.createElement("button");
          startBtn.type = "button";
          startBtn.className = "winui-btn winui-btn-accent";
          startBtn.textContent = "開始升級";
          const cancelBtn = document.createElement("button");
          cancelBtn.type = "button";
          cancelBtn.className = "winui-btn";
          cancelBtn.textContent = "取消";
          startBtn.disabled = mcVersions.length === 0;

          function setUpgrading(on) {
            upgrading = on;
            state.activeModal.locked = on;
            modalClose.disabled = on;
            mcSel.disabled = on;
            loaderSel.disabled = on;
            startBtn.disabled = on;
            progressWrap.hidden = !on;
          }
          const report = (pct, text) => {
            fill.style.inlineSize = `${pct}%`;
            track.setAttribute("aria-valuenow", String(pct));
            statusEl.textContent = text;
          };
          const step = (ms) => new Promise((done) => modalTimeout(done, ms));

          cancelBtn.addEventListener("click", () => {
            if (upgrading) cancelled = true;
            else closeModal();
          });

          startBtn.addEventListener("click", async () => {
            const targetMc = mcSel.value;
            const targetLoader = hasLoaderSelector ? loaderSel.value : targetMc;
            const error = validateUpgradeTarget(srv, targetMc, targetLoader);
            if (error) {
              showError(error);
              return;
            }
            startBtn.disabled = true;
            const ok = await showInlineConfirm(confirmEl, {
              title: "確認核心升級",
              message: `即將把伺服器「${srv.name}」從 ${srv.version}（${srv.loader} ${srv.loaderVersion}）升級至 ${targetMc}（${srv.loader} ${targetLoader}）。\n\n升級前會先自動建立備份，安裝新版核心後將自動啟動伺服器驗證可正常運作，世界、${getModTermInfo(srv).term}與設定檔不會被清除。\n\n是否繼續？`
            });
            if (!ok) {
              startBtn.disabled = false;
              return;
            }
            showError("");
            cancelled = false;
            setUpgrading(true);
            const reqMajor = getRequiredJavaMajor(targetMc);
            const stages = [
              [5, "正在確認目標版本所需的 Java 環境..."],
              [10, "正在建立升級前安全備份..."],
              [24, "正在建立升級前備份（50%）..."],
              [38, "正在建立升級前備份（100%）..."],
              [40, "正在暫存舊核心檔案..."],
              [45, `正在安裝 ${srv.loader} ${targetLoader}...`],
              [70, `正在下載 ${srv.loader} ${targetLoader} 伺服器核心...`],
              [90, "正在更新伺服器設定與啟動腳本..."],
              [92, "正在檢查新版核心結構完整性..."],
              [94, "正在啟動伺服器驗證新版核心..."],
              [97, "正在清理舊核心暫存檔案..."],
              [100, "核心升級完成！"]
            ];
            report(0, "正在準備核心升級...");
            for (const [pct, text] of stages) {
              await step(380);
              if (cancelled) {
                statusEl.textContent = "核心升級已取消";
                setUpgrading(false);
                progressWrap.hidden = false;
                return;
              }
              report(pct, text);
              if (pct === 5 && !state.installedJavas.some((j) => j.major === reqMajor)) {
                setUpgrading(false);
                showError(`本機找不到符合 Minecraft ${targetMc} 所需的 Java ${reqMajor}，請先安裝後再升級`);
                return;
              }
              if (pct === 38) createBackupEntry(srv);
            }
            srv.version = targetMc;
            srv.loaderVersion = targetLoader;
            srv.javaMajor = reqMajor;
            srv.modified = nowDateTimeStr();
            setUpgrading(false);
            resolve(true);
            closeModal();
          });

          footer.append(document.createElement("span"), Object.assign(document.createElement("div"), { className: "winui-input-row" }));
          footer.lastChild.append(startBtn, cancelBtn);
        }
      });
    });
  }

  function openJvmArgsDialog() {
    const mcVer = createMcVerEl ? createMcVerEl.value : "1.21.4";
    const major = getRequiredJavaMajor(mcVer);
    const presets = major >= 21 ? JVM_PRESETS_ZGC : JVM_PRESETS_G1;
    const presetMap = new Set(presets.map((p) => p.opt));
    const checkedOpts = new Set(
      state.customJvmArgs === null
        ? presets.map((p) => p.opt)
        : state.customJvmArgs.filter((a) => presetMap.has(a))
    );
    const customInitial = (state.customJvmArgs || []).filter((a) => !presetMap.has(a));
    let hasCustom = customInitial.length > 0;
    let customText = customInitial.join(" ");

    openModal({
      title: "JVM 參數設定",
      render({ body, footer }) {
        const info = document.createElement("p");
        info.className = "winui-sub-label";
        info.textContent =
          major >= 21
            ? `目前偵測為 Java ${major}，已自動套用 ZGC 低延遲最佳化設定。`
            : `目前偵測為 Java ${major}，已自動套用 G1GC (Aikar's Flags) 最佳化設定。`;

        const card = document.createElement("div");
        card.className = "winui-card";
        card.style.display = "flex";
        card.style.flexDirection = "column";
        card.style.gap = "0.45rem";

        function renderPresetCheckboxes() {
          card.replaceChildren();
          presets.forEach((p) => {
            const label = document.createElement("label");
            label.className = "winui-input-row";
            label.title = p.desc;
            label.style.fontSize = "0.86rem";
            const cb = document.createElement("input");
            cb.type = "checkbox";
            cb.checked = checkedOpts.has(p.opt);
            cb.addEventListener("change", () => {
              if (cb.checked) checkedOpts.add(p.opt);
              else checkedOpts.delete(p.opt);
            });
            label.append(cb, Object.assign(document.createElement("code"), { textContent: p.opt }), Object.assign(document.createElement("span"), { className: "winui-sub-label", textContent: p.desc }));
            card.appendChild(label);
          });
        }
        renderPresetCheckboxes();

        const customWrap = document.createElement("div");
        customWrap.style.display = "flex";
        customWrap.style.flexDirection = "column";
        customWrap.style.gap = "0.4rem";
        const customLabel = document.createElement("label");
        customLabel.className = "winui-input-row";
        const customCb = document.createElement("input");
        customCb.type = "checkbox";
        customCb.checked = hasCustom;
        customLabel.append(customCb, document.createTextNode("其他自訂參數"));
        const customInput = document.createElement("input");
        customInput.className = "winui-input";
        customInput.type = "text";
        customInput.setAttribute("aria-label", "其他自訂 JVM 參數");
        customInput.disabled = !hasCustom;
        customInput.value = customText;
        customInput.placeholder = "例如：-Dfile.encoding=UTF-8";
        customCb.addEventListener("change", () => {
          hasCustom = customCb.checked;
          customInput.disabled = !hasCustom;
        });
        customWrap.append(customLabel, customInput);

        body.append(info, card, customWrap);

        const resetBtn = document.createElement("button");
        resetBtn.type = "button";
        resetBtn.className = "winui-btn";
        resetBtn.textContent = "重設為建議預設";
        resetBtn.addEventListener("click", () => {
          checkedOpts.clear();
          presets.forEach((p) => checkedOpts.add(p.opt));
          customCb.checked = false;
          hasCustom = false;
          customInput.value = "";
          customInput.disabled = true;
          renderPresetCheckboxes();
        });

        const right = document.createElement("div");
        right.className = "winui-input-row";
        const cancelBtn = document.createElement("button");
        cancelBtn.type = "button";
        cancelBtn.className = "winui-btn";
        cancelBtn.textContent = "取消";
        cancelBtn.addEventListener("click", closeModal);
        const applyBtn = document.createElement("button");
        applyBtn.type = "button";
        applyBtn.className = "winui-btn winui-btn-accent";
        applyBtn.textContent = "套用";
        applyBtn.addEventListener("click", () => {
          const finalArgs = [...checkedOpts];
          const rejected = [];
          if (hasCustom && customInput.value.trim()) {
            customInput.value
              .trim()
              .split(/\s+/)
              .forEach((tok) => {
                const bad = DANGEROUS_JVM_PREFIXES.some((prefix) => tok.toLowerCase().startsWith(prefix.toLowerCase()));
                if (bad) rejected.push(tok);
                else finalArgs.push(tok);
              });
          }
          state.customJvmArgs = finalArgs;
          syncJvmSummary();
          closeModal();
          if (rejected.length > 0) {
            showInfoBar("警告", `下列 JVM 參數可執行外部命令，已排除：${rejected.join("、")}`, "warn");
          }
        });
        right.append(applyBtn, cancelBtn);
        footer.append(resetBtn, right);
      }
    });
  }

  // =====================================================
  // Page 2: ManageServerView
  // =====================================================
  const serversRootInput = document.getElementById("sim-servers-root");
  const serverTbody = document.getElementById("sim-server-tbody");
  const manageTableCard = document.getElementById("sim-manage-table-card");
  const manageUnselectedEl = document.getElementById("sim-manage-unselected");
  const manageSelectedEl = document.getElementById("sim-manage-selected");
  const detailsEl = document.getElementById("sim-server-details");
  const toggleRunBtn = document.getElementById("sim-toggle-run-btn");
  const playersManageBtn = document.getElementById("sim-players-btn");
  const manageStatusEl = document.getElementById("sim-manage-status");

  function updateSortIndicators(tableName) {
    const sortInfo = state.sortState[tableName];
    if (!sortInfo) return;
    document.querySelectorAll(`.winui-sort-btn[data-sort-table="${tableName}"]`).forEach((btn) => {
      const active = btn.dataset.sortKey === sortInfo.key;
      const ind = btn.querySelector(".sort-ind");
      if (ind) ind.textContent = active ? (sortInfo.dir === "asc" ? "▲" : "▼") : "";
      btn.closest("th")?.setAttribute("aria-sort", active ? (sortInfo.dir === "asc" ? "ascending" : "descending") : "none");
    });
  }

  function syncServerSelection(serverId) {
    state.selectedServerId = serverId;
    serverTbody?.querySelectorAll("tr[data-server-id]").forEach((row) => {
      row.setAttribute("aria-selected", row.dataset.serverId === serverId ? "true" : "false");
    });
    renderServerDetails();
  }

  function renderServerTable() {
    if (!serverTbody) return;
    if (serversRootInput) serversRootInput.value = state.serversRoot;

    const { key, dir } = state.sortState.servers;
    const mult = dir === "asc" ? 1 : -1;
    const sorted = [...state.servers].sort((a, b) => {
      if (key === "sizeBytes" || key === "backupsCount") {
        const av = key === "sizeBytes" ? a.sizeBytes : a.backups.length;
        const bv = key === "sizeBytes" ? b.sizeBytes : b.backups.length;
        return (av - bv) * mult;
      }
      if (key === "running") {
        return (Number(a.running) - Number(b.running)) * mult;
      }
      return naturalCompare(a[key], b[key]) * mult;
    });
    updateSortIndicators("servers");

    serverTbody.replaceChildren();
    sorted.forEach((srv) => {
      const tr = document.createElement("tr");
      tr.dataset.serverId = srv.id;
      tr.setAttribute("aria-selected", srv.id === state.selectedServerId ? "true" : "false");
      const statusCls = srv.running ? "status-running" : "status-stopped";
      const statusText = srv.running ? "● 執行中" : "○ 已停止";
      const backupText = formatBackupStatus(srv);

      tr.innerHTML = `
        <td><strong>${escHtml(srv.name)}</strong></td>
        <td>${escHtml(srv.version)}</td>
        <td>${escHtml(srv.loader)}</td>
        <td class="${statusCls}">${statusText}</td>
        <td>${escHtml(srv.size)}</td>
        <td>${escHtml(srv.modified)}</td>
        <td data-backup-status="${escHtml(srv.id)}">${escHtml(backupText)}</td>
        <td><code>${escHtml(srv.relPath)}</code></td>`;

      const selectRow = () => syncServerSelection(srv.id);
      bindRowKeys(tr, serverTbody, {
        select: selectRow,
        invoke: () => openServerMonitorWindow(srv),
        remove: () => document.querySelector('[data-sim-action="delete-server"]')?.click()
      });

      tr.addEventListener("click", (e) => {
        e.stopPropagation();
        selectRow();
      });

      tr.addEventListener("dblclick", (e) => {
        e.stopPropagation();
        selectRow();
        openServerMonitorWindow(srv);
      });

      tr.addEventListener("contextmenu", (e) => {
        e.preventDefault();
        e.stopPropagation();
        selectRow();
        showContextMenuAt(e.clientX, e.clientY, [
          { label: "修改記憶體設定", onClick: () => openServerMemoryDialog(srv) },
          { label: "升級核心...", onClick: () => handleUpgradeServer(srv) },
          { label: "變更 Java 環境", onClick: () => handleChangeServerJava(srv) },
          { label: "還原自動偵測 Java", onClick: () => handleResetServerJava(srv) },
          {
            label: "重新偵測伺服器",
            onClick: () => notify(`已重新偵測伺服器：${srv.name}\nMinecraft 版本：${srv.version}\n載入器類型：${srv.loader}\n載入器版本：${srv.loaderVersion}`, "success", "重新偵測完成")
          },
          { separator: true },
          { label: "開啟備份資料夾", onClick: () => handleOpenBackupFolder(srv) },
          { label: "備份設定...", onClick: () => handleBackupSettings(srv) }
        ]);
      });

      serverTbody.appendChild(tr);
    });
  }

  if (manageTableCard) {
    manageTableCard.addEventListener("click", (e) => {
      if (!e.target.closest("tbody tr") && !e.target.closest("th")) {
        syncServerSelection(null);
      }
    });
  }

  function renderServerDetails() {
    const srv = getSelectedServer();
    if (!manageUnselectedEl || !manageSelectedEl || !detailsEl) return;

    if (!srv) {
      manageUnselectedEl.hidden = false;
      manageSelectedEl.hidden = true;
      return;
    }

    manageUnselectedEl.hidden = true;
    manageSelectedEl.hidden = false;

    const absPath = `${state.serversRoot}\\${srv.relPath}`;
    const backupStatusText = formatBackupStatus(srv);
    const cells = [
      ["伺服器名稱：", srv.name],
      ["Minecraft 版本：", srv.version],
      ["載入器類型：", srv.loader],
      ["目前狀態：", srv.running ? "執行中" : "已停止"],
      ["目錄大小：", srv.size],
      ["記憶體配置：", `${srv.minMem ? `${srv.minMem}–` : ""}${srv.maxMem} MB`],
      ["備份狀態：", backupStatusText],
      ["外部備份路徑：", srv.backupPath || "(尚未設定)"],
      ["實體路徑：", absPath]
    ];

    detailsEl.innerHTML = cells
      .map(([k, v]) => `<div><span class="winui-kv-label">${escHtml(k)}</span><span class="winui-kv-val"${k === "備份狀態：" ? ' data-backup-detail=""' : ""}>${escHtml(v)}</span></div>`)
      .join("");

    if (toggleRunBtn) {
      toggleRunBtn.textContent = srv.running ? "停止" : "啟動";
      toggleRunBtn.className = `winui-btn ${srv.running ? "winui-btn-danger" : "winui-btn-accent"}`;
    }
    if (playersManageBtn) {
      playersManageBtn.disabled = srv.running;
    }
  }

  // ----- 備份狀態、執行中備份與排程備份 -----
  /** 進行中的備份（伺服器 id → Promise），對應 LiveBackupCoordinator.IsBackingUp／WaitForIdleAsync */
  const backupsInFlight = new Map();
  /** 排程備份（伺服器 id → 下次備份的實際時間 ms），對應 ScheduledBackupService */
  const backupSchedules = new Map();

  /** 對應 ServerStatusFormatter.FormatBackupStatus */
  function formatBackupStatus(srv, now = Date.now()) {
    let text;
    if (!srv.backupPath) {
      text = "未設定外部備份";
    } else if (srv.backups.length === 0) {
      text = "尚無備份";
    } else {
      const latest = Math.max(...srv.backups.map((b) => parseLocalDateTime(b.created) ?? 0));
      text = latest > 0 ? `${srv.backups.length} 個備份（${formatRelativeTime(latest, now)}）` : `${srv.backups.length} 個備份`;
    }
    const next = backupSchedules.get(srv.id);
    return next === undefined ? text : `${text} · ${formatNextBackupCountdown((next - now) / SIM_HOUR_MS)}`;
  }

  /** 只更新備份狀態文字，不重繪清單以免焦點遺失 */
  function refreshBackupStatusTexts() {
    serverTbody?.querySelectorAll("td[data-backup-status]").forEach((td) => {
      const srv = state.servers.find((s) => s.id === td.dataset.backupStatus);
      const text = srv ? formatBackupStatus(srv) : "";
      if (td.textContent !== text) td.textContent = text;
    });
    const detail = detailsEl?.querySelector("[data-backup-detail]");
    const selected = getSelectedServer();
    if (detail && selected) {
      const text = formatBackupStatus(selected);
      if (detail.textContent !== text) detail.textContent = text;
    }
  }

  /** 伺服器就緒且間隔大於 0 時排程；停止、關閉排程或重新設定時取消或重排 */
  function syncBackupSchedule(srv) {
    if (srv.running && srv.ready && srv.backupIntervalHours > 0) {
      backupSchedules.set(srv.id, Date.now() + srv.backupIntervalHours * SIM_HOUR_MS);
    } else {
      backupSchedules.delete(srv.id);
    }
    refreshBackupStatusTexts();
  }

  function shouldRefreshBackupUi() {
    return !document.hidden && (state.activePage === "manage" || Boolean(state.activeModal?.isMonitor));
  }

  document.addEventListener("visibilitychange", () => {
    if (document.hidden) return;
    if (state.activePage === "manage") refreshBackupStatusTexts();
    state.activeModal?.refreshMonitor?.();
  });

  setInterval(() => {
    if (document.hidden) return;
    const now = Date.now();
    backupSchedules.forEach((next, id) => {
      if (now < next) return;
      const srv = state.servers.find((s) => s.id === id);
      if (!srv || !srv.running || !srv.ready || !(srv.backupIntervalHours > 0)) {
        backupSchedules.delete(id);
        return;
      }
      backupSchedules.set(id, now + srv.backupIntervalHours * SIM_HOUR_MS);
      // 已有進行中的備份時略過本次排程；排程備份成功不顯示通知
      if (!backupsInFlight.has(id)) {
        runBackup(srv).then(() => {
          if (shouldRefreshBackupUi()) refreshBackupStatusTexts();
        });
      }
    });
    if (shouldRefreshBackupUi()) refreshBackupStatusTexts();
  }, 1000);

  function pushConsole(srv, line) {
    srv.consoleLogs.push(line);
    if (srv.consoleLogs.length > 500) {
      srv.consoleLogs.splice(0, srv.consoleLogs.length - 500);
    }
    state.activeModal?.refreshMonitor?.();
  }

  /** 對應 LiveBackupCoordinator.CreateBackupAsync：執行中先 save-off、save-all flush，結束後一定送出 save-on */
  function runBackup(srv, { showProgress = false } = {}) {
    const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
    const setProgress = (text) => {
      if (showProgress && manageStatusEl) manageStatusEl.textContent = text;
    };
    const task = (async () => {
      const live = srv.running;
      if (live) {
        pushConsole(srv, "> save-off");
        pushConsole(srv, `[${nowTimeStr()}] [Server thread/INFO]: Automatic saving is now disabled`);
        pushConsole(srv, "> save-all flush");
        pushConsole(srv, `[${nowTimeStr()}] [Server thread/INFO]: Saving the game (this may take a moment!)`);
        await sleep(500);
        pushConsole(srv, `[${nowTimeStr()}] [Server thread/INFO]: Saved the game`);
      }
      const files = ["world/level.dat", "world/region/r.0.0.mca", "world/region/r.-1.0.mca", "server.properties"];
      setProgress(`正在備份伺服器「${srv.name}」：正在收集伺服器檔案...`);
      for (let i = 0; i < files.length; i++) {
        await sleep((SIM_BACKUP_MS - 500) / files.length);
        setProgress(`正在備份伺服器「${srv.name}」：正在壓縮：${files[i]}（${Math.round(((i + 1) / files.length) * 100)}%）`);
      }
      const entry = createBackupEntry(srv);
      setProgress(`正在備份伺服器「${srv.name}」：備份壓縮完成！`);
      if (live && srv.running) {
        pushConsole(srv, "> save-on");
        pushConsole(srv, `[${nowTimeStr()}] [Server thread/INFO]: Automatic saving is now enabled`);
      }
      return entry;
    })();
    backupsInFlight.set(srv.id, task);
    task.finally(() => backupsInFlight.delete(srv.id));
    return task;
  }

  async function handleStartOrStopServer(srv, startTarget) {
    if (!srv) return;
    if (startTarget) {
      if (srv.running) return;
      const portOf = (s) => s.properties.find((p) => p.key === "server-port")?.val || "25565";
      const conflict = state.servers.find((s) => s !== srv && s.running && portOf(s) === portOf(srv));
      if (conflict) {
        showInfoBar("連接埠衝突", `伺服器「${conflict.name}」正在使用連接埠 ${portOf(srv)}，無法同時啟動「${srv.name}」。請先於「屬性設定」修改其中一台的 server-port。`, "warn");
        return;
      }
      if (state.prefs.autoBackupBeforeStart && srv.backupPath) {
        createBackupEntry(srv);
      }
      srv.running = true;
      srv.ready = false;
      srv.uptimeSec = 1;
      srv.ramUsage = `${Math.round(srv.maxMem * 0.45).toLocaleString()} MB`;
      srv.consoleLogs = [
        "[系統] 伺服器行程已啟動...",
        `[${nowTimeStr()}] [Server thread/INFO]: Starting minecraft server version ${srv.version} (${srv.loader})`
      ];
      updateRunningBadge();
      renderServerTable();
      renderServerDetails();
      showInfoBar("啟動中", `正在啟動「${srv.name}」，就緒時將顯示連線通知。`, "info");

      setTimeout(() => {
        if (!srv.running) return;
        srv.ready = true;
        const port = srv.properties.find((p) => p.key === "server-port")?.val || "25565";
        srv.consoleLogs.push(`[${nowTimeStr()}] [Server thread/INFO]: Done (2.143s)! For help, type "help"`);
        srv.consoleLogs.push("[系統] 伺服器已就緒，完成載入！");
        state.activeModal?.refreshMonitor?.();
        syncBackupSchedule(srv);
        showInfoBar(`伺服器啟動成功 — ${srv.name}`, `已在連接埠 ${port} 開啟服務`, "success");
      }, 700);
    } else {
      if (!srv.running || srv.stopping) return;
      // 對應 ServerStopCoordinator：執行中備份結束並恢復自動存檔後才送出 stop
      const pending = backupsInFlight.get(srv.id);
      if (pending) {
        srv.stopping = true;
        notify(`等待備份完成後停止：${srv.name}`, "info");
        await pending;
        srv.stopping = false;
        if (!srv.running) return;
      }
      srv.running = false;
      srv.ready = false;
      srv.uptimeSec = 0;
      srv.ramUsage = "-";
      srv.onlinePlayers = [];
      srv.consoleLogs.push(`[${nowTimeStr()}] [Server thread/INFO]: Stopping the server`);
      srv.consoleLogs.push(`[系統] 伺服器行程已安全結束（ExitCode: 0）。`);
      updateRunningBadge();
      syncBackupSchedule(srv);
      renderServerTable();
      renderServerDetails();
      state.activeModal?.refreshMonitor?.();
      showInfoBar("已停止伺服器", `「${srv.name}」已完成存檔並正常結束。`, "info");
    }
  }

  function createBackupEntry(srv) {
    const entry = {
      fileName: `backup-${srv.name}-${backupTimestamp()}.zip`,
      size: `${Math.max(25, Math.round(srv.sizeBytes / 1048576 * 0.55))} MB`,
      created: nowDateTimeStr()
    };
    srv.backups.unshift(entry);
    while (srv.backups.length > state.prefs.retention) {
      srv.backups.pop();
    }
    return entry;
  }

  async function handleOpenBackupFolder(srv) {
    if (!srv.backupPath) {
      const ok = await showConfirmDialog({
        title: "尚未設定備份資料夾",
        message: `伺服器「${srv.name}」尚未設定自訂備份路徑。\n\n是否要立即設定外部備份資料夾？`,
        primaryText: "是",
        closeText: "否"
      });
      if (ok) await handleBackupSettings(srv);
      return;
    }
    showInfoBar("開啟備份資料夾", `目標路徑：${srv.backupPath}`, "info");
  }

  /** 開啟備份設定；回傳是否已儲存 */
  function handleBackupSettings(srv) {
    return new Promise((resolve) => {
      openModal({
        title: "備份設定",
        render({ body, footer }) {
          state.activeModal.onCleanup = () => resolve(false);
          const cur = srv.backupPath || `D:\\MC-Backups\\${srv.name}`;
          const hours = srv.backupIntervalHours || 0;
          const options = [0, 1, 3, 6, 12, 24]
            .map((h) => `<option value="${h}"${h === hours ? " selected" : ""}>${h === 0 ? "關閉" : `每 ${h} 小時`}</option>`)
            .join("");
          body.innerHTML = `<p class="winui-sub-label">伺服器：${escHtml(srv.name)}。備份必須存放於伺服器目錄之外的獨立外部資料夾，避免遞迴壓縮風險。</p>
            <label class="winui-label" for="dlg-backup-path">備份資料夾路徑：</label>
            <div class="winui-input-row">
              <input id="dlg-backup-path" class="winui-input" type="text" value="${escHtml(cur)}" readonly>
              <button type="button" class="winui-btn" id="dlg-backup-browse">瀏覽...</button>
            </div>
            <label class="winui-label" for="dlg-backup-interval">排程定時備份：</label>
            <select id="dlg-backup-interval" class="winui-select">${options}</select>
            <p class="winui-sub-label">模擬器示範：排程計時已加速，1 小時以 ${SIM_HOUR_MS / 1000} 秒計算；伺服器就緒後才開始計時，停止即取消。</p>`;
          const pathEl = body.querySelector("#dlg-backup-path");
          const browseBtn = body.querySelector("#dlg-backup-browse");
          const intervalEl = body.querySelector("#dlg-backup-interval");
          browseBtn.addEventListener("click", () => {
            const altA = `D:\\MC-Backups\\${srv.name}`;
            const altB = `E:\\Backups\\Minecraft\\${srv.name}`;
            pathEl.value = pathEl.value.trim() === altA ? altB : altA;
          });
          const cancelBtn = document.createElement("button");
          cancelBtn.type = "button";
          cancelBtn.className = "winui-btn";
          cancelBtn.textContent = "取消";
          cancelBtn.addEventListener("click", closeModal);
          const saveBtn = document.createElement("button");
          saveBtn.type = "button";
          saveBtn.className = "winui-btn winui-btn-accent";
          saveBtn.textContent = "儲存設定";
          saveBtn.addEventListener("click", () => {
            const val = pathEl.value.trim();
            if (!val) {
              showInfoBar("路徑無效", "備份資料夾路徑不可為空。", "warn");
              return;
            }
            const root = state.serversRoot.replace(/[\\/]+$/, "").toLowerCase();
            const target = val.replace(/[\\/]+$/, "").toLowerCase();
            if (target === root || target.startsWith(`${root}\\`) || target.startsWith(`${root}/`)) {
              showInfoBar("安全邊界攔截", "備份路徑不可位於伺服器存放主目錄內。", "warn");
              return;
            }
            srv.backupPath = val;
            srv.backupIntervalHours = Number(intervalEl.value);
            resolve(true);
            closeModal();
            syncBackupSchedule(srv);
            renderServerTable();
            renderServerDetails();
            notify(`已更新伺服器「${srv.name}」備份設定`, "success");
          });
          footer.append(document.createElement("span"), Object.assign(document.createElement("div"), { className: "winui-input-row" }));
          footer.lastChild.append(saveBtn, cancelBtn);
        }
      });
    });
  }

  /** 對應 ServerBackupViewModel.BackupServerAsync */
  async function handleBackupServer(srv) {
    if (!srv) return;
    const isBusy = () => {
      if (!backupsInFlight.has(srv.id)) return false;
      notify(`伺服器「${srv.name}」正在備份中，請稍候`, "info");
      return true;
    };
    if (isBusy()) return;
    if (srv.running) {
      if (srv.stopping) {
        notify(`伺服器「${srv.name}」正在停止，請待停止後再備份`, "warn");
        return;
      }
      if (!srv.ready) {
        notify(`伺服器「${srv.name}」尚在啟動中，請待就緒後再備份`, "warn");
        return;
      }
    }
    if (!srv.backupPath) {
      notify("伺服器尚未設定外部備份資料夾，請先設定儲存位置", "warn", "請設定備份路徑");
      await handleBackupSettings(srv);
      if (!srv.backupPath) return;
    }
    if (srv.running) {
      const ok = await showConfirmDialog({
        title: "執行中備份",
        message: `伺服器「${srv.name}」執行中，將暫停自動存檔進行備份，完成後自動恢復。\n\n是否繼續？`,
        primaryText: "是",
        closeText: "否"
      });
      if (!ok || isBusy()) return;
    }
    const entry = await runBackup(srv, { showProgress: true });
    if (manageStatusEl?.textContent.startsWith(`正在備份伺服器「${srv.name}」`)) manageStatusEl.textContent = "";
    renderServerTable();
    renderServerDetails();
    notify(`已成功建立伺服器「${srv.name}」備份：${entry.fileName}`, "success");
  }

  function openRestoreBackupDialog(srv) {
    if (!srv) return;
    if (!srv.backupPath) {
      showInfoBar("尚未設定備份資料夾", "請先透過右鍵選單「備份設定...」指定外部備份目錄。", "warn");
      return;
    }
    let selectedIdx = srv.backups.length > 0 ? 0 : -1;

    openModal({
      title: `備份還原與管理 — ${srv.name}`,
      size: "is-medium",
      render({ body, footer }) {
        body.innerHTML = `
          <p class="winui-sub-label">選擇備份存檔進行還原（還原前會驗證並保留目前狀態快照，失敗時自動復原，並保留現有日誌與崩潰報告）</p>
          <div class="winui-table-scroll">
            <table class="winui-table">
              <thead><tr><th scope="col">備份檔案名稱</th><th scope="col">檔案大小</th><th scope="col">建立時間</th></tr></thead>
              <tbody id="dlg-restore-tbody"></tbody>
            </table>
          </div>
          <div id="dlg-restore-status" class="winui-sub-label"></div>
          <div id="dlg-restore-confirm" class="winui-form-warning" hidden></div>`;

        const tbody = body.querySelector("#dlg-restore-tbody");
        const statusEl = body.querySelector("#dlg-restore-status");
        const confirmEl = body.querySelector("#dlg-restore-confirm");
        let pendingDeleteIdx = -1;

        function clearDeleteConfirm() {
          pendingDeleteIdx = -1;
          confirmEl.hidden = true;
          confirmEl.replaceChildren();
        }

        function syncRestoreRowSelection() {
          [...tbody.children].forEach((row, i) => {
            row.setAttribute("aria-selected", i === selectedIdx ? "true" : "false");
          });
        }

        function renderList() {
          tbody.replaceChildren();
          if (srv.backups.length === 0) {
            selectedIdx = -1;
            clearDeleteConfirm();
            statusEl.textContent = "此伺服器目前尚無任何備份檔案";
            return;
          }
          if (selectedIdx >= srv.backups.length) selectedIdx = srv.backups.length - 1;
          statusEl.textContent = `共找到 ${srv.backups.length} 份備份`;
          srv.backups.forEach((b, idx) => {
            const tr = document.createElement("tr");
            tr.setAttribute("aria-selected", idx === selectedIdx ? "true" : "false");
            tr.innerHTML = `<td>${escHtml(b.fileName)}</td><td>${escHtml(b.size)}</td><td>${escHtml(b.created)}</td>`;
            const selectBackup = () => {
              selectedIdx = idx;
              clearDeleteConfirm();
              syncRestoreRowSelection();
            };
            tr.addEventListener("click", selectBackup);
            bindRowKeys(tr, tbody, { select: selectBackup, remove: () => delBtn.click() });
            tbody.appendChild(tr);
          });
        }
        renderList();

        const delBtn = document.createElement("button");
        delBtn.type = "button";
        delBtn.className = "winui-btn winui-btn-danger";
        delBtn.textContent = "刪除選取備份";
        delBtn.addEventListener("click", () => {
          if (selectedIdx < 0 || !srv.backups[selectedIdx]) return;
          if (pendingDeleteIdx === selectedIdx) return;
          pendingDeleteIdx = selectedIdx;
          const target = srv.backups[selectedIdx];
          confirmEl.hidden = false;
          confirmEl.replaceChildren();
          const msg = document.createElement("span");
          msg.textContent = `確定要永久刪除「${target.fileName}」嗎？`;
          const actions = document.createElement("div");
          actions.className = "winui-input-row mt-1";
          const yesBtn = document.createElement("button");
          yesBtn.type = "button";
          yesBtn.className = "winui-btn winui-btn-danger";
          yesBtn.textContent = "確認刪除";
          yesBtn.addEventListener("click", () => {
            const idxToRemove = pendingDeleteIdx;
            const removed = srv.backups[idxToRemove];
            clearDeleteConfirm();
            if (!removed) return;
            srv.backups.splice(idxToRemove, 1);
            renderList();
            renderServerTable();
            renderServerDetails();
            showInfoBar("已刪除備份", removed.fileName, "info");
          });
          const noBtn = document.createElement("button");
          noBtn.type = "button";
          noBtn.className = "winui-btn";
          noBtn.textContent = "取消";
          noBtn.addEventListener("click", clearDeleteConfirm);
          actions.append(yesBtn, noBtn);
          confirmEl.append(msg, actions);
        });

        const right = document.createElement("div");
        right.className = "winui-input-row";
        const cancelBtn = document.createElement("button");
        cancelBtn.type = "button";
        cancelBtn.className = "winui-btn";
        cancelBtn.textContent = "取消";
        cancelBtn.addEventListener("click", closeModal);
        const restoreBtn = document.createElement("button");
        restoreBtn.type = "button";
        restoreBtn.className = "winui-btn winui-btn-accent";
        restoreBtn.textContent = "開始還原";
        restoreBtn.addEventListener("click", async () => {
          if (srv.running) {
            showInfoBar("無法還原", "伺服器正在執行中，請先停止後再進行還原。", "warn");
            return;
          }
          if (selectedIdx < 0 || !srv.backups[selectedIdx]) {
            showInfoBar("未選取備份", "請先選取要還原的備份檔案。", "warn");
            return;
          }
          const chosen = srv.backups[selectedIdx];
          const ok = await showConfirmDialog({
            title: "確認還原備份",
            message: `確定要將備份「${chosen.fileName}」還原至伺服器「${srv.name}」嗎？\n\n此操作將以備份內容覆蓋現有伺服器檔案，且無法復原。`,
            primaryText: "確定",
            primaryDanger: true,
            closeText: "取消"
          });
          if (!ok) {
            openRestoreBackupDialog(srv);
            return;
          }
          showInfoBar("還原完成", `伺服器「${srv.name}」已成功還原備份「${chosen.fileName}」！`, "success");
        });
        right.append(restoreBtn, cancelBtn);
        footer.append(delBtn, right);
      }
    });
  }

  function openServerMemoryDialog(srv) {
    openModal({
      title: `修改伺服器記憶體設定 — ${srv.name}`,
      render({ body, footer }) {
        body.innerHTML = `
          <div class="winui-sub-label">目前伺服器：${escHtml(srv.name)} (${escHtml(srv.loader)} ${escHtml(srv.version)})</div>
          <div class="u-accent winui-text-sm">系統實體記憶體：${SYSTEM_MEMORY_MB.toLocaleString()} MB</div>
          <div class="winui-card u-flex u-dir-col u-gap-lg">
            <div>
              <label class="winui-label" for="dlg-srv-maxmem">最大記憶體（-Xmx，單位 MB）：</label>
              <input id="dlg-srv-maxmem" class="winui-input mt-1" type="number" value="${srv.maxMem}">
            </div>
            <div>
              <label class="winui-label" for="dlg-srv-minmem">最小初始記憶體（-Xms，單位 MB，可留空）：</label>
              <input id="dlg-srv-minmem" class="winui-input mt-1" type="number" value="${srv.minMem ?? ""}">
            </div>
          </div>
          <div id="dlg-srv-mem-err" class="winui-form-warning" hidden></div>`;

        const maxEl = body.querySelector("#dlg-srv-maxmem");
        const minEl = body.querySelector("#dlg-srv-minmem");
        const errEl = body.querySelector("#dlg-srv-mem-err");

        const cancelBtn = document.createElement("button");
        cancelBtn.type = "button";
        cancelBtn.className = "winui-btn";
        cancelBtn.textContent = "取消";
        cancelBtn.addEventListener("click", closeModal);
        const saveBtn = document.createElement("button");
        saveBtn.type = "button";
        saveBtn.className = "winui-btn winui-btn-accent";
        saveBtn.textContent = "儲存設定";
        saveBtn.addEventListener("click", () => {
          const maxVal = Number.parseInt(maxEl.value, 10);
          const minRaw = minEl.value.trim();
          const minVal = minRaw === "" ? null : Number.parseInt(minRaw, 10);
          if (Number.isNaN(maxVal) || maxVal < 512) {
            errEl.textContent = "最大記憶體至少須為 512 MB";
            errEl.hidden = false;
            return;
          }
          if (minVal !== null && (Number.isNaN(minVal) || minVal <= 0 || minVal > maxVal)) {
            errEl.textContent = "最小記憶體須大於 0 且不可超過最大記憶體";
            errEl.hidden = false;
            return;
          }
          const clampedMax = Math.min(maxVal, SYSTEM_MEMORY_MB);
          const clampedMin = minVal === null ? null : Math.min(minVal, SYSTEM_MEMORY_MB);
          if (clampedMax !== maxVal) {
            showInfoBar("記憶體已自動調整", `設定記憶體超出系統總實體記憶體 (${SYSTEM_MEMORY_MB} MB)，已自動調整為上限值 ${SYSTEM_MEMORY_MB} MB`, "warn");
          }
          srv.maxMem = clampedMax;
          srv.minMem = clampedMin;
          renderServerDetails();
          closeModal();
          showInfoBar("完成", `已更新伺服器「${srv.name}」記憶體設定`, "success");
        });
        footer.append(document.createElement("span"), Object.assign(document.createElement("div"), { className: "winui-input-row" }));
        footer.lastChild.append(saveBtn, cancelBtn);
      }
    });
  }

  /** 匯入外部伺服器（對應 ImportServerDialog／ImportServerViewModel），支援目錄、ZIP 與 .mrpack */
  function openImportServerDialog() {
    let mode = "copy";
    // 已載入的 .mrpack 內容與可選檔案勾選狀態（預設不勾）
    let mrpack = null;

    openModal({
      title: "匯入外部 Minecraft 伺服器",
      render({ body, footer }) {
        body.innerHTML = `
          <p class="winui-sub-label">支援從本機資料夾、ZIP 壓縮檔或 Modrinth 模組包（.mrpack）匯入伺服器</p>
          <div>
            <label class="winui-label" for="dlg-imp-src">來源路徑（目錄、.zip 或 .mrpack）：</label>
            <div class="winui-input-row mt-1">
              <input id="dlg-imp-src" class="winui-input" type="text" placeholder="請選擇或輸入本機資料夾 / ZIP / .mrpack 路徑...">
            </div>
            <div class="winui-actions-wrap mt-1">
              <button type="button" class="winui-btn" id="dlg-imp-dir">瀏覽資料夾</button>
              <button type="button" class="winui-btn" id="dlg-imp-zip">瀏覽 ZIP</button>
              <button type="button" class="winui-btn" id="dlg-imp-mrpack">從 Modrinth 模組包 (.mrpack)</button>
            </div>
          </div>
          <div>
            <label class="winui-label" for="dlg-imp-name">匯入後的伺服器名稱：</label>
            <input id="dlg-imp-name" class="winui-input mt-1" type="text" placeholder="例如 Vanilla-Classic">
          </div>
          <div id="dlg-imp-mrpack-pane" class="u-flex u-dir-col u-gap-md" hidden>
            <div id="dlg-imp-mrpack-summary" class="winui-sub-label"></div>
            <div id="dlg-imp-optional-wrap" hidden>
              <div class="winui-label mb-1">可選檔案（預設不勾選，請勾選要一併下載的項目）：</div>
              <div class="winui-card u-flex u-dir-col u-gap-sm u-scroll-y" id="dlg-imp-optional" role="group" aria-label="模組包可選檔案清單"></div>
            </div>
          </div>
          <div id="dlg-imp-mode-pane">
            <div class="winui-label mb-1">匯入方式：</div>
            <div class="winui-input-row u-gap-xl">
              <label class="winui-input-row"><input type="radio" name="dlg-imp-mode" value="copy" checked> 複製（保留原始來源）</label>
              <label class="winui-input-row"><input type="radio" name="dlg-imp-mode" value="move"> 遷移（匯入完成後移除原始來源）</label>
            </div>
          </div>
          <div id="dlg-imp-err" class="winui-form-warning" hidden></div>
          <div id="dlg-imp-move-confirm" class="winui-form-warning" hidden></div>`;

        const srcEl = body.querySelector("#dlg-imp-src");
        const nameEl = body.querySelector("#dlg-imp-name");
        const errEl = body.querySelector("#dlg-imp-err");
        const moveConfirmEl = body.querySelector("#dlg-imp-move-confirm");
        const mrpackPane = body.querySelector("#dlg-imp-mrpack-pane");
        const mrpackSummary = body.querySelector("#dlg-imp-mrpack-summary");
        const optionalWrap = body.querySelector("#dlg-imp-optional-wrap");
        const optionalList = body.querySelector("#dlg-imp-optional");
        const modePane = body.querySelector("#dlg-imp-mode-pane");
        optionalList.style.maxBlockSize = "150px";
        const submitBtn = document.createElement("button");
        submitBtn.type = "button";
        submitBtn.className = "winui-btn winui-btn-accent";
        submitBtn.textContent = "開始匯入";

        function resetImportWarnings() {
          errEl.hidden = true;
          moveConfirmEl.hidden = true;
          moveConfirmEl.replaceChildren();
        }

        function setMrpack(manifest) {
          mrpack = manifest ? { manifest, selected: new Set() } : null;
          mrpackPane.hidden = !mrpack;
          modePane.hidden = Boolean(mrpack);
          optionalList.replaceChildren();
          if (!mrpack) return;
          const required = manifest.files.filter((f) => !f.optional).length;
          const optional = manifest.files.filter((f) => f.optional);
          mrpackSummary.textContent = `${manifest.name}（Minecraft ${manifest.mc} ／ ${manifest.loader} ${manifest.loaderVersion}，必要檔案 ${required} 個、可選檔案 ${optional.length} 個）`;
          optionalWrap.hidden = optional.length === 0;
          optional.forEach((f) => {
            const label = document.createElement("label");
            label.className = "winui-input-row";
            label.title = f.size;
            const cb = document.createElement("input");
            cb.type = "checkbox";
            cb.addEventListener("change", () => {
              if (cb.checked) mrpack.selected.add(f.path);
              else mrpack.selected.delete(f.path);
            });
            label.append(cb, document.createTextNode(f.path));
            optionalList.appendChild(label);
          });
        }

        function pickSource(path, name, manifest = null) {
          srcEl.value = path;
          nameEl.value = name;
          setMrpack(manifest);
          resetImportWarnings();
        }

        body.querySelector("#dlg-imp-dir").addEventListener("click", () => pickSource("D:\\OldServers\\Quilt-SMP", "Quilt-SMP"));
        body.querySelector("#dlg-imp-zip").addEventListener("click", () => pickSource("D:\\Downloads\\Vanilla-1.20.4-Backup.zip", "Vanilla-1.20.4-Backup"));
        body.querySelector("#dlg-imp-mrpack").addEventListener("click", () => pickSource(MRPACK_DEMO.path, MRPACK_DEMO.name, MRPACK_DEMO));
        srcEl.addEventListener("input", () => {
          if (mrpack && srcEl.value.trim() !== MRPACK_DEMO.path) setMrpack(null);
          resetImportWarnings();
        });
        nameEl.addEventListener("input", resetImportWarnings);
        body.querySelectorAll('input[name="dlg-imp-mode"]').forEach((r) => {
          r.addEventListener("change", () => {
            if (r.checked) mode = r.value;
            resetImportWarnings();
          });
        });

        function baseServer(n, fields) {
          return {
            id: n,
            name: n,
            running: false,
            ready: false,
            sizeBytes: 285000000,
            size: "271.8 MB",
            created: nowDateTimeStr(),
            modified: nowDateTimeStr(),
            backupPath: "",
            backupIntervalHours: 0,
            javaPath: "",
            relPath: n,
            minMem: 1024,
            maxMem: 4096,
            uptimeSec: 0,
            ramUsage: "-",
            backups: [],
            onlinePlayers: [],
            cmdHistory: [],
            properties: DEFAULT_PROPERTIES.map((p) => ({ ...p })),
            usercache: [],
            ops: [],
            whitelist: [],
            bannedPlayers: [],
            bannedIps: [],
            ...fields
          };
        }

        /** 依模組包必要檔案與勾選的可選檔案建立本地模組清單 */
        function modsFromMrpack({ manifest, selected }) {
          return manifest.files
            .filter((f) => f.modId && (!f.optional || selected.has(f.path)))
            .map((f) => {
              const cat = MODRINTH_CATALOG.find((c) => c.id === f.modId);
              const fileName = f.path.slice(f.path.lastIndexOf("/") + 1);
              return {
                id: f.modId,
                name: cat?.name ?? fileName,
                version: cat?.latest ?? "-",
                latestCompat: cat?.latest ?? "-",
                fileName,
                author: cat?.author ?? "-",
                loader: manifest.loader.toLowerCase(),
                platform: "Modrinth",
                size: f.size,
                modified: nowDateTimeStr(),
                enabled: true,
                selected: false,
                desc: cat?.desc ?? "由 .mrpack 模組包安裝"
              };
            });
        }

        function finishImport(n) {
          state.selectedServerId = n;
          updateRunningBadge();
          closeModal();
          switchPage("manage");
          notify("伺服器匯入成功！已更新至伺服器管理清單", "success");
        }

        const cancelBtn = document.createElement("button");
        cancelBtn.type = "button";
        cancelBtn.className = "winui-btn";
        cancelBtn.textContent = "取消";
        cancelBtn.addEventListener("click", closeModal);
        submitBtn.addEventListener("click", async () => {
          const s = srcEl.value.trim();
          const n = nameEl.value.trim();
          errEl.hidden = true;
          if (!s) {
            errEl.textContent = "請先選取來源目錄、ZIP 或 .mrpack 模組包";
            errEl.hidden = false;
            return;
          }
          if (!n) {
            errEl.textContent = "請輸入匯入後的伺服器名稱";
            errEl.hidden = false;
            return;
          }
          if (state.servers.some((x) => x.name.toLowerCase() === n.toLowerCase())) {
            errEl.textContent = `伺服器「${n}」已存在，請使用其他名稱`;
            errEl.hidden = false;
            return;
          }

          if (mrpack || s.toLowerCase().endsWith(".mrpack")) {
            const pack = mrpack ?? { manifest: MRPACK_DEMO, selected: new Set() };
            const { manifest } = pack;
            state.servers.push(baseServer(n, {
              version: manifest.mc,
              loader: manifest.loader,
              loaderVersion: manifest.loaderVersion,
              javaMajor: getRequiredJavaMajor(manifest.mc),
              consoleLogs: [`[系統] 已依模組包「${manifest.name}」建立 ${manifest.loader} ${manifest.mc} 伺服器並下載模組。`]
            }));
            state.modsByServer[n] = modsFromMrpack(pack);
            finishImport(n);
            return;
          }

          if (mode === "move") {
            submitBtn.disabled = true;
            const ok = await showInlineConfirm(moveConfirmEl, {
              title: "確認遷移匯入",
              message: `您選擇了「遷移」模式，匯入完成後將會移除原始來源：\n${s}\n\n確定要繼續遷移匯入嗎？`,
              danger: true
            });
            submitBtn.disabled = false;
            if (!ok) return;
          }

          const isQuilt = s.toLowerCase().includes("quilt");
          const loader = isQuilt ? "Quilt" : "Vanilla";
          const version = isQuilt ? "1.21.1" : "1.20.4";
          state.servers.push(baseServer(n, {
            version,
            loader,
            loaderVersion: isQuilt ? "0.27.1" : version,
            javaMajor: getRequiredJavaMajor(version),
            consoleLogs: [`[系統] 已透過安全匯入流程建立伺服器「${n}」（偵測載入器：${loader}）。`]
          }));
          if (loader === "Quilt") state.modsByServer[n] = [];
          finishImport(n);
        });
        footer.append(document.createElement("span"), Object.assign(document.createElement("div"), { className: "winui-input-row" }));
        footer.lastChild.append(submitBtn, cancelBtn);
      }
    });
  }

  // =====================================================
  // Floating Window 1: ServerMonitorWindow
  // =====================================================
  function classifyLogLevel(line) {
    if (/^\[系統\]|^>>>|\[\d{2}:\d{2}:\d{2}\]\s*\[系統\]/.test(line)) return "system";
    if (/\/(?:ERROR|FATAL)\]:|\[ERROR\]|\[FATAL\]/i.test(line)) return "error";
    if (/\/WARN\]:|\[WARN\]/i.test(line)) return "warn";
    return "info";
  }

  function appendHighlightedLogText(container, text, queryLower) {
    if (!queryLower) {
      container.textContent = text;
      return;
    }
    const textLower = text.toLowerCase();
    let cursor = 0;
    let idx = textLower.indexOf(queryLower);
    while (idx >= 0) {
      if (idx > cursor) {
        container.appendChild(document.createTextNode(text.slice(cursor, idx)));
      }
      const mark = document.createElement("mark");
      mark.className = "log-highlight";
      mark.textContent = text.slice(idx, idx + queryLower.length);
      container.appendChild(mark);
      cursor = idx + queryLower.length;
      idx = textLower.indexOf(queryLower, cursor);
    }
    if (cursor < text.length) {
      container.appendChild(document.createTextNode(text.slice(cursor)));
    }
  }

  function openServerMonitorWindow(srv) {
    if (!srv) return;
    let histCursor = -1;
    let logFontSizePx = 13;

    openModal({
      title: `伺服器主控台監控 — ${srv.name}`,
      size: "is-wide",
      render({ body, footer }) {
        state.activeModal.isMonitor = true;
        body.innerHTML = `
          <div class="winui-card winui-setting-row">
            <div class="winui-stat-pills">
              <button type="button" class="winui-btn winui-btn-danger" id="mon-kill-btn">強制終止</button>
              <span class="winui-stat-pill" id="mon-ram-pill"></span>
              <span class="winui-stat-pill" id="mon-ver-pill"></span>
              <span class="winui-stat-pill u-accent u-bold" id="mon-player-pill"></span>
              <span class="winui-stat-pill" id="mon-uptime-pill"></span>
            </div>
            <div class="winui-actions-wrap">
              <label class="winui-input-row winui-text-xs"><input type="checkbox" id="mon-autoscroll" checked> 自動捲動</label>
              <button type="button" class="winui-btn winui-btn-success" id="mon-start-btn">啟動</button>
              <button type="button" class="winui-btn winui-btn-danger" id="mon-stop-btn">停止</button>
              <button type="button" class="winui-btn" id="mon-clear-btn">清除日誌</button>
              <button type="button" class="winui-btn" id="mon-refresh-btn" data-sim-f5>重新整理</button>
            </div>
          </div>
          <div class="winui-monitor-grid u-my0">
            <div class="winui-console-panel u-minh-310">
              <div class="winui-console-bar">
                <span>伺服器終端輸出</span>
                <div class="winui-monitor-toolbar">
                  <input id="mon-log-search" class="winui-input winui-max-w-170" type="search" aria-label="搜尋主控台日誌" placeholder="搜尋日誌 (Ctrl+F)...">
                  <select id="mon-log-level" class="winui-select winui-max-w-110 u-flex-none" aria-label="篩選日誌等級">
                    <option value="all" selected>全部等級</option>
                    <option value="info">INFO</option>
                    <option value="warn">WARN</option>
                    <option value="error">ERROR</option>
                  </select>
                  <button type="button" class="winui-btn winui-btn-sm" id="mon-font-dec" title="縮小字型">A-</button>
                  <button type="button" class="winui-btn winui-btn-sm" id="mon-font-inc" title="放大字型">A+</button>
                  <button type="button" class="winui-btn winui-btn-sm" id="mon-crash-btn">檢視最新崩潰報告</button>
                  <button type="button" class="winui-btn winui-btn-sm" id="mon-copy-logs">複製全部日誌</button>
                </div>
              </div>
              <div id="mon-logs-box" class="winui-console-logs u-maxh-260"></div>
            </div>
            <div class="winui-card u-flex u-dir-col u-gap-md">
              <div class="u-bold">線上玩家</div>
              <div class="winui-sub-label">左鍵複製名稱 · 右鍵執行管理指令</div>
              <div class="u-flex u-dir-col u-gap-sm" id="mon-players-list"></div>
            </div>
          </div>`;

        footer.innerHTML = `
          <div class="winui-quick-cmds">
            <span class="winui-sub-label">常用指令：</span>
            <button type="button" class="winui-btn winui-btn-sm" data-quick-cmd="list">list</button>
            <button type="button" class="winui-btn winui-btn-sm" data-quick-cmd="save-all">save-all</button>
            <button type="button" class="winui-btn winui-btn-sm" data-quick-cmd="whitelist reload">whitelist reload</button>
          </div>
          <form id="mon-cmd-form" class="winui-input-row u-w-full">
            <input id="mon-cmd-input" class="winui-input u-mono" type="text" aria-label="主控台指令" placeholder="在此輸入指令 (help, list, say Hello, op AlexBuilder, save-all, stop)... 支援 ↑/↓ 歷史指令">
            <button type="submit" class="winui-btn winui-btn-accent" id="mon-cmd-send">傳送指令</button>
          </form>`;

        const killBtn = body.querySelector("#mon-kill-btn");
        const ramPill = body.querySelector("#mon-ram-pill");
        const verPill = body.querySelector("#mon-ver-pill");
        const playerPill = body.querySelector("#mon-player-pill");
        const uptimePill = body.querySelector("#mon-uptime-pill");
        const autoScrollCb = body.querySelector("#mon-autoscroll");
        const startBtn = body.querySelector("#mon-start-btn");
        const stopBtn = body.querySelector("#mon-stop-btn");
        const clearBtn = body.querySelector("#mon-clear-btn");
        const refreshBtn = body.querySelector("#mon-refresh-btn");
        const logSearchInput = body.querySelector("#mon-log-search");
        const logLevelSel = body.querySelector("#mon-log-level");
        const fontDecBtn = body.querySelector("#mon-font-dec");
        const fontIncBtn = body.querySelector("#mon-font-inc");
        const crashBtn = body.querySelector("#mon-crash-btn");
        const copyBtn = body.querySelector("#mon-copy-logs");
        const logsBox = body.querySelector("#mon-logs-box");
        const playersList = body.querySelector("#mon-players-list");
        const quickCmdBtns = footer.querySelectorAll("[data-quick-cmd]");
        const cmdForm = footer.querySelector("#mon-cmd-form");
        const cmdInput = footer.querySelector("#mon-cmd-input");
        const cmdSend = footer.querySelector("#mon-cmd-send");

        logsBox.style.fontSize = `${logFontSizePx}px`;

        function adjustLogFontSize(delta) {
          logFontSizePx = Math.min(24, Math.max(10, logFontSizePx + delta));
          logsBox.style.fontSize = `${logFontSizePx}px`;
        }

        function resolvePlayerUuid(name) {
          const cached = srv.usercache.find((u) => u.name.toLowerCase() === name.toLowerCase());
          return cached?.uuid || `00000000-0000-4000-8000-${name.padEnd(12, "0").slice(0, 12).replace(/[^0-9a-f]/gi, "a")}`;
        }

        function sendConsoleCommand(rawText) {
          if (!srv.running) return;
          const raw = rawText.trim();
          if (!raw) return;
          srv.cmdHistory.push(raw);
          histCursor = -1;
          srv.consoleLogs.push(`> ${raw}`);
          const parts = raw.split(/\s+/);
          const cmd = parts[0].toLowerCase();
          if (cmd === "help") {
            srv.consoleLogs.push(`[${nowTimeStr()}] [Server thread/INFO]: 可用模擬指令：help, list, say <訊息>, op <玩家>, deop <玩家>, kick <玩家>, ban <玩家>, whitelist reload, save-all, stop`);
          } else if (cmd === "list") {
            const maxP = srv.properties.find((p) => p.key === "max-players")?.val || "20";
            srv.consoleLogs.push(`[${nowTimeStr()}] [Server thread/INFO]: There are ${srv.onlinePlayers.length} of a max of ${maxP} players online: ${srv.onlinePlayers.join(", ")}`);
          } else if (cmd === "say" && parts.length > 1) {
            srv.consoleLogs.push(`[${nowTimeStr()}] [Server thread/INFO]: [Server] ${raw.slice(4)}`);
          } else if (cmd === "op" && parts.length > 1) {
            const target = parts[1];
            if (!srv.ops.some((o) => o.name.toLowerCase() === target.toLowerCase())) {
              srv.ops.push({ name: target, uuid: resolvePlayerUuid(target), level: 4, bypass: false });
            }
            srv.consoleLogs.push(`[${nowTimeStr()}] [Server thread/INFO]: Made ${target} a server operator`);
          } else if (cmd === "deop" && parts.length > 1) {
            const target = parts[1];
            srv.ops = srv.ops.filter((o) => o.name.toLowerCase() !== target.toLowerCase());
            srv.consoleLogs.push(`[${nowTimeStr()}] [Server thread/INFO]: Made ${target} no longer a server operator`);
          } else if (cmd === "kick" && parts.length > 1) {
            const target = parts[1];
            srv.onlinePlayers = srv.onlinePlayers.filter((p) => p.toLowerCase() !== target.toLowerCase());
            srv.consoleLogs.push(`[${nowTimeStr()}] [Server thread/INFO]: Kicked ${target}: Kicked by an operator`);
          } else if (cmd === "ban" && parts.length > 1) {
            const target = parts[1];
            srv.onlinePlayers = srv.onlinePlayers.filter((p) => p.toLowerCase() !== target.toLowerCase());
            if (!srv.bannedPlayers.some((b) => b.name.toLowerCase() === target.toLowerCase())) {
              srv.bannedPlayers.push({
                name: target,
                uuid: resolvePlayerUuid(target),
                reason: "由主控台管理員封鎖",
                created: nowDateTimeStr()
              });
            }
            srv.consoleLogs.push(`[${nowTimeStr()}] [Server thread/INFO]: Banned ${target}: Banned by an operator`);
          } else if (cmd === "whitelist" && parts[1]?.toLowerCase() === "reload") {
            srv.consoleLogs.push(`[${nowTimeStr()}] [Server thread/INFO]: Reloaded the whitelist`);
          } else if (cmd === "save-all") {
            srv.consoleLogs.push(`[${nowTimeStr()}] [Server thread/INFO]: Saved the game`);
          } else if (cmd === "stop") {
            handleStartOrStopServer(srv, false);
          } else {
            srv.consoleLogs.push(`[${nowTimeStr()}] [Server thread/INFO]: 已送出指令至標準輸入：${raw}`);
          }
          refreshMonitor();
        }

        function refreshMonitor() {
          const maxPlayers = srv.properties.find((p) => p.key === "max-players")?.val || "20";
          killBtn.disabled = !srv.running;
          startBtn.disabled = srv.running;
          stopBtn.disabled = !srv.running;
          cmdInput.disabled = !srv.running;
          cmdSend.disabled = !srv.running;
          quickCmdBtns.forEach((b) => {
            b.disabled = !srv.running;
          });
          ramPill.textContent = srv.ramUsage;
          verPill.textContent = srv.version;
          playerPill.textContent = `${srv.onlinePlayers.length} / ${maxPlayers}`;
          uptimePill.textContent = formatDuration(srv.uptimeSec);

          const levelFilter = logLevelSel.value;
          const queryLower = logSearchInput.value.trim().toLowerCase();
          logsBox.replaceChildren();
          srv.consoleLogs.forEach((line) => {
            const level = classifyLogLevel(line);
            if (levelFilter !== "all" && level !== levelFilter) return;
            if (queryLower && !line.toLowerCase().includes(queryLower)) return;
            const div = document.createElement("div");
            div.className = `winui-log-line is-${level}`;
            appendHighlightedLogText(div, line, queryLower);
            logsBox.appendChild(div);
          });
          if (autoScrollCb.checked) {
            logsBox.scrollTop = logsBox.scrollHeight;
          }

          playersList.replaceChildren();
          if (srv.onlinePlayers.length === 0) {
            const empty = document.createElement("div");
            empty.className = "winui-sub-label";
            empty.textContent = "無玩家線上";
            playersList.appendChild(empty);
          } else {
            srv.onlinePlayers.forEach((player) => {
              const pBtn = document.createElement("button");
              pBtn.type = "button";
              pBtn.className = "winui-context-item";
              pBtn.textContent = `● ${player}`;
              pBtn.title = "左鍵複製玩家名稱；右鍵開啟管理選單";
              const openPlayerMenu = (x, y) => {
                showContextMenuAt(x, y, [
                  {
                    label: "複製玩家名稱",
                    onClick: async () => {
                      if (await copyPlainText(player)) {
                        srv.consoleLogs.push(`[系統] 已複製玩家名稱「${player}」至剪貼簿`);
                        refreshMonitor();
                      } else {
                        showInfoBar("無法複製", "瀏覽器不允許存取剪貼簿。", "warn");
                      }
                    }
                  },
                  { separator: true },
                  { label: "設為管理員 (op)", onClick: () => sendConsoleCommand(`op ${player}`) },
                  { label: "移除管理員 (deop)", onClick: () => sendConsoleCommand(`deop ${player}`) },
                  { label: "踢出玩家 (kick)", onClick: () => sendConsoleCommand(`kick ${player}`) },
                  { label: "封鎖玩家 (ban)", danger: true, onClick: () => sendConsoleCommand(`ban ${player}`) }
                ]);
              };
              pBtn.addEventListener("click", async () => {
                if (await copyPlainText(player)) {
                  srv.consoleLogs.push(`[系統] 已複製玩家名稱「${player}」至剪貼簿`);
                  refreshMonitor();
                } else {
                  showInfoBar("無法複製", "瀏覽器不允許存取剪貼簿。", "warn");
                }
              });
              pBtn.addEventListener("contextmenu", (e) => {
                e.preventDefault();
                e.stopPropagation();
                openPlayerMenu(e.clientX, e.clientY);
              });
              pBtn.addEventListener("keydown", (e) => {
                if (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) {
                  e.preventDefault();
                  const r = pBtn.getBoundingClientRect();
                  openPlayerMenu(r.left + 12, r.bottom);
                }
              });
              playersList.appendChild(pBtn);
            });
          }
        }

        state.activeModal.refreshMonitor = refreshMonitor;
        const timerId = setInterval(() => {
          if (srv.running) {
            srv.uptimeSec += 1;
            if (!document.hidden) uptimePill.textContent = formatDuration(srv.uptimeSec);
          }
        }, 1000);
        state.activeModal.onCleanup = () => clearInterval(timerId);

        logSearchInput.addEventListener("input", refreshMonitor);
        logLevelSel.addEventListener("change", refreshMonitor);
        fontDecBtn.addEventListener("click", () => adjustLogFontSize(-1));
        fontIncBtn.addEventListener("click", () => adjustLogFontSize(1));
        logsBox.addEventListener("wheel", (e) => {
          if (!e.ctrlKey && !e.metaKey) return;
          e.preventDefault();
          adjustLogFontSize(e.deltaY < 0 ? 1 : -1);
        }, { passive: false });
        crashBtn.addEventListener("click", async () => {
          if (!srv.crashReport) {
            showInfoBar("無崩潰報告", `伺服器「${srv.name}」的 crash-reports 資料夾目前沒有崩潰報告。`, "info");
            return;
          }
          await showConfirmDialog({
            title: `最新崩潰報告 — ${srv.crashReport.fileName}`,
            message: `發生時間：${srv.crashReport.time}\n\n${srv.crashReport.summary}`,
            primaryText: "關閉",
            closeText: ""
          });
          openServerMonitorWindow(srv);
        });
        quickCmdBtns.forEach((b) => {
          b.addEventListener("click", () => sendConsoleCommand(b.dataset.quickCmd));
        });

        startBtn.addEventListener("click", () => handleStartOrStopServer(srv, true).then(refreshMonitor));
        stopBtn.addEventListener("click", () => handleStartOrStopServer(srv, false).then(refreshMonitor));
        killBtn.addEventListener("click", () => {
          srv.consoleLogs.push(">>> 強制終止伺服器行程...");
          srv.running = false;
          srv.ready = false;
          srv.uptimeSec = 0;
          srv.ramUsage = "-";
          srv.onlinePlayers = [];
          updateRunningBadge();
          syncBackupSchedule(srv);
          renderServerTable();
          renderServerDetails();
          refreshMonitor();
          showInfoBar("已強制終止行程", "已釋放 JVM 記憶體並解除執行登錄。", "warn");
        });
        clearBtn.addEventListener("click", () => {
          srv.consoleLogs = [];
          refreshMonitor();
        });
        refreshBtn.addEventListener("click", () => {
          refreshMonitor();
          showInfoBar("已重新整理主控台", "已重新載入日誌緩衝區與行程狀態。", "info");
        });
        copyBtn.addEventListener("click", async () => {
          if (await copyPlainText(srv.consoleLogs.join("\n"))) {
            showInfoBar("已複製日誌內容", `共複製 ${srv.consoleLogs.length} 行主控台輸出。`, "success");
          } else {
            showInfoBar("無法複製", "瀏覽器不允許存取剪貼簿。", "warn");
          }
        });

        cmdInput.addEventListener("keydown", (e) => {
          if (e.key === "ArrowUp") {
            e.preventDefault();
            if (srv.cmdHistory.length === 0) return;
            histCursor = histCursor < 0 ? srv.cmdHistory.length - 1 : Math.max(0, histCursor - 1);
            cmdInput.value = srv.cmdHistory[histCursor] || "";
          } else if (e.key === "ArrowDown") {
            e.preventDefault();
            if (histCursor < 0) return;
            histCursor += 1;
            if (histCursor >= srv.cmdHistory.length) {
              histCursor = -1;
              cmdInput.value = "";
            } else {
              cmdInput.value = srv.cmdHistory[histCursor] || "";
            }
          }
        });

        cmdForm.addEventListener("submit", (e) => {
          e.preventDefault();
          const raw = cmdInput.value.trim();
          if (!raw || !srv.running) return;
          cmdInput.value = "";
          sendConsoleCommand(raw);
        });

        refreshMonitor();
      }
    });
  }

  // =====================================================
  // Floating Window 2: PlayerManagementDialog (4 tabs)
  // =====================================================
  function isValidIpv4(ip) {
    if (!/^(\d{1,3}\.){3}\d{1,3}$/.test(ip)) return false;
    return ip.split(".").every((part) => {
      if (part.length > 1 && part.startsWith("0")) return false;
      const n = Number(part);
      return n >= 0 && n <= 255;
    });
  }

  function isValidIpv6(ip) {
    if (!ip || !ip.includes(":")) return false;
    const zoneIdx = ip.indexOf("%");
    const addr = zoneIdx >= 0 ? ip.slice(0, zoneIdx) : ip;
    if (zoneIdx >= 0 && ip.slice(zoneIdx + 1).length === 0) return false;
    const parts = addr.split("::");
    if (parts.length > 2) return false;
    const hasDoubleColon = parts.length === 2;
    const left = parts[0] ? parts[0].split(":") : [];
    const right = hasDoubleColon && parts[1] ? parts[1].split(":") : [];
    let ipv4Tail = 0;
    const tailGroups = hasDoubleColon ? right : left;
    if (tailGroups.length > 0 && tailGroups[tailGroups.length - 1].includes(".")) {
      if (!isValidIpv4(tailGroups.pop())) return false;
      ipv4Tail = 2;
    }
    const hexGroupRe = /^[0-9a-fA-F]{1,4}$/;
    if (!left.every((g) => hexGroupRe.test(g)) || !right.every((g) => hexGroupRe.test(g))) return false;
    const totalGroups = left.length + right.length + ipv4Tail;
    return hasDoubleColon ? totalGroups < 8 : totalGroups === 8;
  }

  function openPlayerManagementDialog(srv) {
    if (!srv) return;
    if (!ensureServerStopped(srv, "管理伺服器名單")) return;

    const draft = {
      ops: srv.ops.map((x) => ({ ...x })),
      whitelist: srv.whitelist.map((x) => ({ ...x })),
      bannedPlayers: srv.bannedPlayers.map((x) => ({ ...x })),
      bannedIps: srv.bannedIps.map((x) => ({ ...x }))
    };
    let activeTab = "ops";
    let searchTxt = "";

    openModal({
      title: "伺服器名單管理",
      size: "is-wide",
      render({ body, footer }) {
        body.innerHTML = `
          <div class="winui-players-split u-flex-1">
            <div class="winui-card u-flex u-dir-col u-gap-md">
              <div class="u-bold">曾連線玩家名冊 (usercache)</div>
              <input id="dlg-uc-search" class="winui-input u-flex-none" type="search" aria-label="搜尋曾連線玩家" placeholder="搜尋玩家名稱...">
              <div class="u-flex u-dir-col u-gap-sm u-scroll-y u-maxh-320" id="dlg-uc-list"></div>
            </div>
            <div class="winui-card u-flex u-dir-col u-gap-lg">
              <div class="winui-tab-row u-mb0">
                <button type="button" class="winui-btn winui-btn-accent" id="dlg-ptab-btn-ops" data-ptab="ops" aria-controls="dlg-ptab-pane">管理員名單 (ops.json)</button>
                <button type="button" class="winui-btn" id="dlg-ptab-btn-whitelist" data-ptab="whitelist" aria-controls="dlg-ptab-pane">白名單 (whitelist.json)</button>
                <button type="button" class="winui-btn" id="dlg-ptab-btn-banp" data-ptab="banp" aria-controls="dlg-ptab-pane">封鎖玩家 (banned-players)</button>
                <button type="button" class="winui-btn" id="dlg-ptab-btn-banip" data-ptab="banip" aria-controls="dlg-ptab-pane">封鎖 IP (banned-ips)</button>
              </div>
              <div class="u-flex-1 u-scroll-y" id="dlg-ptab-pane"></div>
            </div>
          </div>`;

        const ucSearch = body.querySelector("#dlg-uc-search");
        const ucList = body.querySelector("#dlg-uc-list");
        const ptabPane = body.querySelector("#dlg-ptab-pane");
        const tabBtns = body.querySelectorAll("[data-ptab]");
        const tabList = [...tabBtns];
        ptabPane.setAttribute("role", "tabpanel");
        initTabList(tabList, (b) => b.click());

        function renderUsercache() {
          const q = searchTxt.trim().toLowerCase();
          const items = srv.usercache.filter((u) => !q || u.name.toLowerCase().includes(q));
          ucList.innerHTML = items.length === 0
            ? `<div class="winui-sub-label">無符合條件的玩家</div>`
            : items
              .map(
                (u) => `<div class="u-p-45 u-border u-r6 u-bg">
                    <div><strong>${escHtml(u.name)}</strong></div>
                    <div class="winui-sub-label u-mono u-fs-72">${escHtml(u.uuid)}</div>
                    <div class="winui-sub-label u-fs-72">到期：${escHtml(u.expires)}</div>
                  </div>`
              )
              .join("");
        }

        function renderTabPane() {
          const activeBtn = tabList.find((b) => b.dataset.ptab === activeTab);
          syncTabs(tabList, activeBtn);
          if (activeBtn) ptabPane.setAttribute("aria-labelledby", activeBtn.id);

          if (activeTab === "ops") {
            const knownPlayers = new Map();
            srv.usercache.forEach((u) => knownPlayers.set(u.name, u.uuid));
            draft.ops.forEach((o) => knownPlayers.set(o.name, o.uuid));
            const rows = [...knownPlayers.entries()];

            ptabPane.innerHTML = `
              <div class="winui-sub-label mb-1">權限等級說明：1=繞過重生保護 · 2=使用指令方塊與傳送 · 3=踢出/封鎖玩家 · 4=停止伺服器（最高權限）</div>
              <div class="winui-table-scroll">
                <table class="winui-table">
                  <thead><tr><th scope="col">管理員</th><th scope="col">玩家名稱</th><th scope="col">權限等級</th><th scope="col">略過人數限制</th><th scope="col">UUID</th></tr></thead>
                  <tbody>
                    ${rows
                .map(([name, uuid]) => {
                  const op = draft.ops.find((o) => o.name === name);
                  return `<tr>
                          <td><input type="checkbox" aria-label="${escHtml(name)} 為管理員" data-op-toggle="${escHtml(name)}" data-uuid="${escHtml(uuid)}" ${op ? "checked" : ""}></td>
                          <td>${escHtml(name)}</td>
                          <td><select class="winui-select" aria-label="${escHtml(name)} 權限等級" data-op-level="${escHtml(name)}" ${op ? "" : "disabled"}>
                            ${[1, 2, 3, 4].map((lv) => `<option value="${lv}" ${(op?.level || 4) === lv ? "selected" : ""}>${lv}</option>`).join("")}
                          </select></td>
                          <td><input type="checkbox" aria-label="${escHtml(name)} 可略過人數上限" data-op-bypass="${escHtml(name)}" ${op?.bypass ? "checked" : ""} ${op ? "" : "disabled"}></td>
                          <td><code>${escHtml(uuid)}</code></td>
                        </tr>`;
                })
                .join("")}
                  </tbody>
                </table>
              </div>`;

            ptabPane.querySelectorAll("[data-op-toggle]").forEach((cb) => {
              cb.addEventListener("change", () => {
                const n = cb.dataset.opToggle;
                const uuid = cb.dataset.uuid;
                if (cb.checked) {
                  if (!draft.ops.some((o) => o.name === n)) {
                    draft.ops.push({ name: n, uuid, level: 4, bypass: false });
                  }
                } else {
                  draft.ops = draft.ops.filter((o) => o.name !== n);
                }
                renderTabPane();
              });
            });
            ptabPane.querySelectorAll("[data-op-level]").forEach((sel) => {
              sel.addEventListener("change", () => {
                const op = draft.ops.find((o) => o.name === sel.dataset.opLevel);
                if (op) op.level = Number.parseInt(sel.value, 10);
              });
            });
            ptabPane.querySelectorAll("[data-op-bypass]").forEach((cb) => {
              cb.addEventListener("change", () => {
                const op = draft.ops.find((o) => o.name === cb.dataset.opBypass);
                if (op) op.bypass = cb.checked;
              });
            });
          } else if (activeTab === "whitelist") {
            const candidates = srv.usercache.filter((u) => !draft.whitelist.some((w) => w.name === u.name));
            ptabPane.innerHTML = `
              <div class="winui-input-row mb-1">
                <select id="dlg-wl-pick" class="winui-select" aria-label="選擇要加入白名單的玩家">
                  ${candidates.length ? candidates.map((u) => `<option value="${escHtml(u.name)}">${escHtml(u.name)}</option>`).join("") : `<option value="">(曾連線玩家皆已在白名單)</option>`}
                </select>
                <button type="button" class="winui-btn winui-btn-accent" id="dlg-wl-add" ${candidates.length ? "" : "disabled"}>加入白名單</button>
              </div>
              <div class="winui-table-scroll">
                <table class="winui-table">
                  <thead><tr><th scope="col">玩家名稱</th><th scope="col">UUID</th><th scope="col">移除</th></tr></thead>
                  <tbody>
                    ${draft.whitelist
                .map(
                  (w) => `<tr>
                          <td>${escHtml(w.name)}</td>
                          <td><code>${escHtml(w.uuid)}</code></td>
                          <td><button type="button" class="winui-btn winui-btn-danger" data-wl-rem="${escHtml(w.name)}">移除</button></td>
                        </tr>`
                )
                .join("")}
                  </tbody>
                </table>
              </div>`;

            ptabPane.querySelector("#dlg-wl-add")?.addEventListener("click", () => {
              const picked = ptabPane.querySelector("#dlg-wl-pick")?.value;
              const found = srv.usercache.find((u) => u.name === picked);
              if (found) {
                draft.whitelist.push({ name: found.name, uuid: found.uuid });
                renderTabPane();
              }
            });
            ptabPane.querySelectorAll("[data-wl-rem]").forEach((b) => {
              b.addEventListener("click", () => {
                draft.whitelist = draft.whitelist.filter((w) => w.name !== b.dataset.wlRem);
                renderTabPane();
              });
            });
          } else if (activeTab === "banp") {
            const candidates = srv.usercache.filter((u) => !draft.bannedPlayers.some((b) => b.name === u.name));
            ptabPane.innerHTML = `
              <div class="winui-input-row mb-1">
                <select id="dlg-bp-pick" class="winui-select u-maxw-165" aria-label="選擇要封鎖的玩家">
                  ${candidates.length ? candidates.map((u) => `<option value="${escHtml(u.name)}">${escHtml(u.name)}</option>`).join("") : `<option value="">(無可選玩家)</option>`}
                </select>
                <input id="dlg-bp-reason" class="winui-input" type="text" aria-label="玩家封鎖原因" placeholder="封鎖原因 (選填)">
                <button type="button" class="winui-btn winui-btn-danger" id="dlg-bp-add" ${candidates.length ? "" : "disabled"}>封鎖玩家</button>
              </div>
              <div class="winui-table-scroll">
                <table class="winui-table">
                  <thead><tr><th scope="col">玩家名稱</th><th scope="col">封鎖原因</th><th scope="col">封鎖時間</th><th scope="col">UUID</th><th scope="col">解除封鎖</th></tr></thead>
                  <tbody>
                    ${draft.bannedPlayers
                .map(
                  (b) => `<tr>
                          <td>${escHtml(b.name)}</td><td>${escHtml(b.reason)}</td><td>${escHtml(b.created)}</td>
                          <td><code>${escHtml(b.uuid)}</code></td>
                          <td><button type="button" class="winui-btn" data-bp-unban="${escHtml(b.name)}">解除封鎖</button></td>
                        </tr>`
                )
                .join("")}
                  </tbody>
                </table>
              </div>`;

            ptabPane.querySelector("#dlg-bp-add")?.addEventListener("click", () => {
              const picked = ptabPane.querySelector("#dlg-bp-pick")?.value;
              const found = srv.usercache.find((u) => u.name === picked);
              const reason = ptabPane.querySelector("#dlg-bp-reason")?.value.trim() || "違反伺服器管理規定";
              if (found) {
                draft.bannedPlayers.push({
                  name: found.name,
                  uuid: found.uuid,
                  reason,
                  created: nowDateTimeStr()
                });
                renderTabPane();
              }
            });
            ptabPane.querySelectorAll("[data-bp-unban]").forEach((b) => {
              b.addEventListener("click", () => {
                draft.bannedPlayers = draft.bannedPlayers.filter((x) => x.name !== b.dataset.bpUnban);
                renderTabPane();
              });
            });
          } else {
            ptabPane.innerHTML = `
              <div class="winui-sub-label mb-1">支援 IPv4／IPv6 位址封鎖，將寫入 banned-ips.json 並於儲存時套用</div>
              <div class="winui-input-row mb-1">
                <input id="dlg-ip-val" class="winui-input" type="text" aria-label="要封鎖的 IP 位址" placeholder="輸入 IP 位址 (例如 198.51.100.24)">
                <input id="dlg-ip-reason" class="winui-input" type="text" aria-label="IP 封鎖原因" placeholder="封鎖原因 (選填)">
                <button type="button" class="winui-btn winui-btn-danger" id="dlg-ip-add">封鎖 IP</button>
              </div>
              <div class="winui-table-scroll">
                <table class="winui-table">
                  <thead><tr><th scope="col">IP 位址</th><th scope="col">封鎖原因</th><th scope="col">封鎖時間</th><th scope="col">操作</th></tr></thead>
                  <tbody>
                    ${draft.bannedIps
                .map(
                  (b) => `<tr>
                          <td><code>${escHtml(b.ip)}</code></td><td>${escHtml(b.reason)}</td><td>${escHtml(b.created)}</td>
                          <td><button type="button" class="winui-btn" data-ip-unban="${escHtml(b.ip)}">解除封鎖</button></td>
                        </tr>`
                )
                .join("")}
                  </tbody>
                </table>
              </div>`;

            ptabPane.querySelector("#dlg-ip-add")?.addEventListener("click", () => {
              const ip = ptabPane.querySelector("#dlg-ip-val")?.value.trim() || "";
              const reason = ptabPane.querySelector("#dlg-ip-reason")?.value.trim() || "由管理員封鎖";
              if (!isValidIpv4(ip) && !isValidIpv6(ip)) {
                showInfoBar("IP 格式不正確", "請輸入有效的 IPv4 或 IPv6 位址。", "warn");
                return;
              }
              if (!draft.bannedIps.some((x) => x.ip === ip)) {
                draft.bannedIps.push({ ip, reason, created: nowDateTimeStr() });
              }
              renderTabPane();
            });
            ptabPane.querySelectorAll("[data-ip-unban]").forEach((b) => {
              b.addEventListener("click", () => {
                draft.bannedIps = draft.bannedIps.filter((x) => x.ip !== b.dataset.ipUnban);
                renderTabPane();
              });
            });
          }
        }

        tabBtns.forEach((b) => {
          b.addEventListener("click", () => {
            activeTab = b.dataset.ptab;
            renderTabPane();
          });
        });
        ucSearch.addEventListener("input", () => {
          searchTxt = ucSearch.value;
          renderUsercache();
        });

        renderUsercache();
        renderTabPane();

        const status = document.createElement("span");
        status.className = "winui-sub-label";
        status.textContent = "變更將於按下「儲存變更」後原子寫入 JSON 設定檔";
        const right = document.createElement("div");
        right.className = "winui-input-row";
        const cancelBtn = document.createElement("button");
        cancelBtn.type = "button";
        cancelBtn.className = "winui-btn";
        cancelBtn.textContent = "取消";
        cancelBtn.addEventListener("click", closeModal);
        const saveBtn = document.createElement("button");
        saveBtn.type = "button";
        saveBtn.className = "winui-btn winui-btn-accent";
        saveBtn.textContent = "儲存變更";
        saveBtn.addEventListener("click", () => {
          srv.ops = draft.ops;
          srv.whitelist = draft.whitelist;
          srv.bannedPlayers = draft.bannedPlayers;
          srv.bannedIps = draft.bannedIps;
          closeModal();
          showInfoBar("名單變更已儲存", `已同步更新「${srv.name}」的 ops / whitelist / ban JSON 設定。`, "success");
        });
        right.append(saveBtn, cancelBtn);
        footer.append(status, right);
      }
    });
  }

  // =====================================================
  // Floating Window 3: ServerPropertiesDialog
  // =====================================================
  function openServerPropertiesDialog(srv, restoredState = null) {
    if (!srv) return;

    const draftProps = restoredState?.draftProps ?? srv.properties.map((p) => ({ ...p }));
    let query = restoredState?.query ?? "";
    let category = restoredState?.category ?? "全部";
    const initialStatus = restoredState?.status ?? "";

    openModal({
      title: "編輯伺服器屬性",
      size: "is-medium",
      render({ body, footer }) {
        body.innerHTML = `
          <div class="winui-input-row">
            <input id="dlg-prop-search" class="winui-input" type="search" aria-label="搜尋伺服器屬性" placeholder="搜尋屬性名稱或中文說明...">
            <select id="dlg-prop-cat" class="winui-select u-maxw-150" aria-label="屬性分類">
              <option value="全部" selected>全部</option>
              <option value="基本設定">基本設定</option>
              <option value="遊戲設定">遊戲設定</option>
              <option value="世界設定">世界設定</option>
              <option value="網路與安全">網路與安全</option>
              <option value="遠端與進階">遠端與進階</option>
              <option value="自訂屬性">自訂屬性</option>
            </select>
            <button type="button" class="winui-btn winui-btn-danger" id="dlg-prop-reset-all">全部還原預設值</button>
          </div>
          <div id="dlg-prop-warn" class="winui-infobar" data-level="warn" role="status" hidden></div>
          <div id="dlg-prop-list" class="winui-prop-list"></div>`;

        const searchEl = body.querySelector("#dlg-prop-search");
        const warnEl = body.querySelector("#dlg-prop-warn");

        // 與主程式相同：屬性變更時即時更新高風險設定警示
        function updateSecurityWarning() {
          const rconEnabled = draftProps.find((p) => p.key === "enable-rcon")?.val === "true";
          const rconPass = draftProps.find((p) => p.key === "rcon.password")?.val ?? "";
          const onlineMode = draftProps.find((p) => p.key === "online-mode")?.val !== "false";
          const warnings = [];
          if (rconEnabled && rconPass.trim().length < 8) {
            warnings.push("已啟用 RCON 但密碼過短或未設定，可能造成遠端未授權存取風險");
          }
          if (!onlineMode) {
            warnings.push("已關閉正版驗證（online-mode=false），請務必搭配白名單或防火牆防護");
          }
          warnEl.textContent = warnings.join("；");
          warnEl.hidden = warnings.length === 0;
        }
        const catEl = body.querySelector("#dlg-prop-cat");
        const listEl = body.querySelector("#dlg-prop-list");
        searchEl.value = query;
        catEl.value = category;

        function renderList() {
          const q = query.trim().toLowerCase();
          const items = draftProps.filter((p) => {
            if (category !== "全部" && p.cat !== category) return false;
            if (q && !p.key.toLowerCase().includes(q) && !p.desc.toLowerCase().includes(q)) return false;
            return true;
          });

          listEl.replaceChildren();
          items.forEach((p) => {
            const row = document.createElement("div");
            row.className = "winui-prop-row";

            const info = document.createElement("div");
            info.innerHTML = `<strong>${escHtml(p.key)}</strong> <span class="winui-pill-tag">${escHtml(p.cat)}</span>
              <div class="winui-sub-label">${escHtml(p.desc)}（預設：<code>${escHtml(p.def)}</code>）</div>`;

            const editorWrap = document.createElement("div");
            if (p.type === "boolean") {
              const lbl = document.createElement("label");
              lbl.className = "winui-input-row";
              const cb = document.createElement("input");
              cb.type = "checkbox";
              cb.checked = p.val === "true";
              cb.addEventListener("change", () => {
                p.val = cb.checked ? "true" : "false";
                updateSecurityWarning();
              });
              lbl.append(cb, document.createTextNode("啟用"));
              editorWrap.appendChild(lbl);
            } else if (p.type === "options") {
              const sel = document.createElement("select");
              sel.className = "winui-select";
              sel.setAttribute("aria-label", p.key);
              p.options.forEach((optVal) => {
                const opt = document.createElement("option");
                opt.value = optVal;
                opt.textContent = optVal;
                if (p.val === optVal) opt.selected = true;
                sel.appendChild(opt);
              });
              sel.addEventListener("change", () => {
                p.val = sel.value;
                updateSecurityWarning();
              });
              editorWrap.appendChild(sel);
            } else {
              const inp = document.createElement("input");
              inp.className = "winui-input";
              inp.type = "text";
              inp.setAttribute("aria-label", p.key);
              inp.value = p.val;
              inp.addEventListener("input", () => {
                p.val = inp.value;
                updateSecurityWarning();
              });
              editorWrap.appendChild(inp);
            }

            const resetBtn = document.createElement("button");
            resetBtn.type = "button";
            resetBtn.className = "winui-btn";
            resetBtn.textContent = "預設";
            resetBtn.addEventListener("click", () => {
              p.val = p.def;
              renderList();
              updateSecurityWarning();
            });

            row.append(info, editorWrap, resetBtn);
            listEl.appendChild(row);
          });
        }

        searchEl.addEventListener("input", () => {
          query = searchEl.value;
          renderList();
        });
        catEl.addEventListener("change", () => {
          category = catEl.value;
          renderList();
        });
        body.querySelector("#dlg-prop-reset-all").addEventListener("click", async () => {
          const ok = await showConfirmDialog({
            title: "確認還原預設",
            message: "確定要將所有伺服器設定屬性還原為預設值嗎？",
            primaryText: "確定",
            primaryDanger: true
          });
          if (ok) {
            draftProps.forEach((p) => {
              p.val = p.def;
            });
          }
          openServerPropertiesDialog(srv, { draftProps, query, category, status: ok ? "已將所有屬性還原為官方預設值" : "" });
        });
        renderList();
        updateSecurityWarning();

        const status = document.createElement("span");
        status.className = "winui-sub-label";
        status.setAttribute("role", "status");
        status.textContent = initialStatus;
        const right = document.createElement("div");
        right.className = "winui-input-row";
        const cancelBtn = document.createElement("button");
        cancelBtn.type = "button";
        cancelBtn.className = "winui-btn";
        cancelBtn.textContent = "取消";
        cancelBtn.addEventListener("click", closeModal);
        const saveBtn = document.createElement("button");
        saveBtn.type = "button";
        saveBtn.className = "winui-btn winui-btn-accent";
        saveBtn.textContent = "儲存變更";
        saveBtn.addEventListener("click", () => {
          // 與主程式相同：驗證失敗時在視窗下方顯示原因，不關閉視窗
          const portProp = draftProps.find((p) => p.key === "server-port");
          const portNum = Number(portProp?.val);
          if (!Number.isInteger(portNum) || portNum < 1 || portNum > 65534) {
            status.textContent = "「server-port」設定值無效：連接埠 server-port 必須在 1 到 65534 之間";
            return;
          }
          const viewProp = draftProps.find((p) => p.key === "view-distance");
          const viewNum = Number(viewProp?.val);
          if (!Number.isInteger(viewNum) || viewNum < 2 || viewNum > 32) {
            status.textContent = "「view-distance」設定值無效：距離必須介於 2 到 32 之間";
            return;
          }
          srv.properties = draftProps;
          closeModal();
          showInfoBar("完成", `伺服器「${srv.name}」屬性設定已更新`, "success");
        });
        right.append(saveBtn, cancelBtn);
        footer.append(status, right);
      }
    });
  }

  // =====================================================
  // Page 3: ModsView (Local + Online + Modals)
  // =====================================================
  const modsServerSelect = document.getElementById("sim-mods-server");
  const modsTbody = document.getElementById("sim-mods-tbody");
  const modSearchInput = document.getElementById("sim-mod-search");
  const modFilterSelect = document.getElementById("sim-mod-filter");
  const modSelectionHint = document.getElementById("sim-mod-selection-hint");
  const btnCheckUpdate = document.getElementById("sim-mod-check-update");
  const btnSelectAll = document.getElementById("sim-mod-select-all");
  const btnBatchToggle = document.getElementById("sim-mod-batch-toggle");
  const btnDeleteMods = document.getElementById("sim-mod-delete");
  const modTabs = document.querySelectorAll("[data-mod-tab]");
  const modsLocalPane = document.getElementById("sim-mods-local-pane");
  const modsOnlinePane = document.getElementById("sim-mods-online-pane");
  const onlineHintEl = document.getElementById("sim-online-hint");
  const onlineQueryEl = document.getElementById("sim-online-query");
  const onlinePlatformEl = document.getElementById("sim-online-platform");
  const onlineSortEl = document.getElementById("sim-online-sort");
  const onlineSearchBtn = document.getElementById("sim-online-search-btn");
  const onlineTbody = document.getElementById("sim-online-tbody");
  const onlineResultHint = document.getElementById("sim-online-result-hint");
  const onlineQueueHint = document.getElementById("sim-online-queue-hint");
  const btnOpenModPage = document.getElementById("sim-open-mod-page");
  const btnViewQueue = document.getElementById("sim-view-queue-btn");
  const btnClearQueue = document.getElementById("sim-clear-queue-btn");
  const btnInstallQueue = document.getElementById("sim-install-queue-btn");

  function getModCapableServers() {
    return state.servers.filter((s) => ["Paper", "Fabric", "Forge", "NeoForge", "Quilt"].includes(s.loader));
  }

  function getModTermInfo(srv = getActiveModServer()) {
    const isPaper = srv?.loader === "Paper";
    return {
      isPaper,
      term: isPaper ? "外掛" : "模組",
      folder: isPaper ? "plugins" : "mods"
    };
  }

  /** 依目標伺服器切換「模組／外掛」用語（Paper 管理 plugins/ 外掛） */
  function syncModTerms() {
    const { term } = getModTermInfo();
    const setText = (id, text) => {
      const el = document.getElementById(id);
      if (el) el.textContent = text;
    };
    setText("sim-mods-title", `${term}管理`);
    setText("sim-mods-subheading", `本地${term}清單與線上探索`);
    setText("sim-mods-local-tab", `本地${term}`);
    setText("sim-mod-import-btn", `匯入${term}`);
    setText("sim-mod-open-folder", `開啟${term}資料夾`);
    setText("sim-mod-delete", `刪除已選取${term}`);
    setText("sim-mod-export-btn", `匯出${term}清單`);
    setText("sim-mod-col-name", `${term}名稱`);
    setText("sim-online-col-name", `${term}名稱`);
    setText("sim-online-search-btn", `搜尋${term}`);
    if (modSearchInput) {
      modSearchInput.placeholder = `搜尋本地${term}...`;
      modSearchInput.setAttribute("aria-label", `搜尋本地${term}`);
    }
    if (modFilterSelect) {
      modFilterSelect.setAttribute("aria-label", `篩選${term}啟用狀態`);
    }
    if (onlineQueryEl) {
      onlineQueryEl.placeholder = `輸入${term}名稱搜尋...`;
      onlineQueryEl.setAttribute("aria-label", `搜尋線上${term}`);
    }
  }

  function syncModServerOptions() {
    if (!modsServerSelect) return;
    const eligible = getModCapableServers();
    const prev = modsServerSelect.value;
    modsServerSelect.replaceChildren();
    if (eligible.length === 0) {
      const opt = document.createElement("option");
      opt.value = "";
      opt.textContent = "目前尚無支援模組或外掛的伺服器";
      modsServerSelect.appendChild(opt);
      return;
    }
    eligible.forEach((s) => {
      const opt = document.createElement("option");
      opt.value = s.name;
      opt.textContent = `${s.name} (${s.version} · ${s.loader})`;
      modsServerSelect.appendChild(opt);
    });
    if (eligible.some((s) => s.name === prev)) {
      modsServerSelect.value = prev;
    }
    syncModTerms();
  }

  function getActiveModServer() {
    const name = modsServerSelect?.value;
    return state.servers.find((s) => s.name === name) || null;
  }

  function getCurrentLocalMods() {
    const srv = getActiveModServer();
    if (!srv) return [];
    if (!state.modsByServer[srv.name]) state.modsByServer[srv.name] = [];
    return state.modsByServer[srv.name];
  }

  function syncModToolbarButtons(filtered) {
    const { term } = getModTermInfo();
    const selectedCount = filtered.filter((m) => m.selected).length;
    if (btnCheckUpdate) btnCheckUpdate.disabled = selectedCount < 1;
    if (btnBatchToggle) btnBatchToggle.disabled = selectedCount < 2;
    if (btnDeleteMods) btnDeleteMods.disabled = selectedCount < 1;
    if (btnSelectAll) {
      btnSelectAll.textContent = filtered.length > 0 && selectedCount === filtered.length ? "取消全選" : "全選";
    }
    if (modSelectionHint) {
      modSelectionHint.textContent =
        selectedCount > 0
          ? `已選取 ${selectedCount} 個${term}（Ctrl+按一下可增減選取；≥1 可檢查更新，≥2 可批次切換）`
          : "支援 Ctrl+按一下多選或按「全選」以解鎖批次切換與檢查更新；右鍵列可複製資訊或刪除";
    }
  }

  /** 目前搜尋與篩選條件下顯示的本地模組 */
  function getVisibleLocalMods() {
    const query = (modSearchInput?.value || "").trim().toLowerCase();
    const filterMode = modFilterSelect ? modFilterSelect.value : "全部";
    return getCurrentLocalMods().filter((m) => {
      if (filterMode === "已啟用" && !m.enabled) return false;
      if (filterMode === "已停用" && m.enabled) return false;
      if (query && !m.name.toLowerCase().includes(query) && !m.fileName.toLowerCase().includes(query)) return false;
      return true;
    });
  }

  function renderModsTable() {
    if (!modsTbody) return;
    const { term, folder } = getModTermInfo();
    const all = getCurrentLocalMods();
    const filtered = getVisibleLocalMods();

    const { key, dir } = state.sortState.localMods;
    const mult = dir === "asc" ? 1 : -1;
    filtered.sort((a, b) => naturalCompare(a[key], b[key]) * mult);
    updateSortIndicators("localMods");
    syncModToolbarButtons(filtered);

    modsTbody.replaceChildren();
    if (filtered.length === 0) {
      modsTbody.innerHTML = `<tr><td colspan="9" class="status-stopped">目前沒有符合篩選條件的本地${escHtml(term)}</td></tr>`;
      return;
    }

    const rowEntries = [];
    const syncLocalModSelectionUI = () => {
      rowEntries.forEach(({ tr, mod }) => {
        tr.setAttribute("aria-selected", mod.selected ? "true" : "false");
      });
      syncModToolbarButtons(filtered);
    };

    filtered.forEach((mod) => {
      const tr = document.createElement("tr");
      tr.setAttribute("aria-selected", mod.selected ? "true" : "false");
      rowEntries.push({ tr, mod });

      const tdCheck = document.createElement("td");
      const cb = document.createElement("input");
      cb.type = "checkbox";
      cb.checked = mod.enabled;
      cb.setAttribute("aria-label", `啟用 ${mod.name}`);
      cb.addEventListener("click", (e) => e.stopPropagation());
      cb.addEventListener("change", () => {
        mod.enabled = cb.checked;
        mod.fileName = mod.enabled
          ? mod.fileName.replace(/\.jar\.disabled$/i, ".jar")
          : mod.fileName.endsWith(".jar")
            ? `${mod.fileName}.disabled`
            : mod.fileName;
        showInfoBar(`切換${term}狀態`, `${mod.name} 已${mod.enabled ? "啟用" : "停用"}（${mod.fileName}）。`, mod.enabled ? "success" : "info");
        renderModsTable();
      });
      tdCheck.appendChild(cb);
      tr.appendChild(tdCheck);

      const cells = [
        `<strong>${escHtml(mod.name)}</strong>`,
        escHtml(mod.version),
        escHtml(mod.author),
        escHtml(mod.loader),
        escHtml(mod.platform),
        escHtml(mod.size),
        escHtml(mod.modified),
        escHtml(mod.desc)
      ];
      cells.forEach((html, idx) => {
        const td = document.createElement("td");
        td.innerHTML = html;
        if (idx === cells.length - 1) {
          td.className = "winui-td-ellipsis";
          td.title = mod.desc;
        }
        tr.appendChild(td);
      });

      tr.addEventListener("click", (e) => {
        if (e.ctrlKey || e.metaKey) {
          mod.selected = !mod.selected;
        } else {
          all.forEach((x) => {
            x.selected = x === mod;
          });
        }
        syncLocalModSelectionUI();
      });
      bindRowKeys(tr, modsTbody, {
        select: () => {
          all.forEach((x) => {
            x.selected = x === mod;
          });
          syncLocalModSelectionUI();
        },
        remove: () => document.querySelector('[data-sim-action="mod-delete"]')?.click()
      });

      tr.addEventListener("contextmenu", (e) => {
        e.preventDefault();
        all.forEach((x) => {
          x.selected = x === mod;
        });
        syncLocalModSelectionUI();
        showContextMenuAt(e.clientX, e.clientY, [
          {
            label: `複製${term}資訊`,
            onClick: async () => {
              const txt = `${term}名稱: ${mod.name}\n版本: ${mod.version}\n狀態: ${mod.enabled ? "啟用" : "停用"}\n載入器: ${mod.loader}`;
              if (await copyPlainText(txt)) {
                showInfoBar(`已複製${term}資訊`, mod.name, "success");
              } else {
                showInfoBar("無法複製", "瀏覽器不允許存取剪貼簿。", "warn");
              }
            }
          },
          {
            label: "在資料夾中顯示",
            onClick: () => showInfoBar("在資料夾中顯示", `${state.serversRoot}\\${getActiveModServer()?.name}\\${folder}\\${mod.fileName}`, "info")
          },
          {
            label: `刪除${term}`,
            danger: true,
            onClick: async () => {
              const ok = await showConfirmDialog({
                title: `確認刪除${term}`,
                message: `確定要刪除「${mod.name}」嗎？`,
                primaryText: "刪除",
                primaryDanger: true
              });
              if (ok) {
                const arr = getCurrentLocalMods();
                const idx = arr.indexOf(mod);
                if (idx >= 0) arr.splice(idx, 1);
                renderModsTable();
                showInfoBar(`已刪除${term}`, mod.name, "info");
              }
            }
          }
        ]);
      });

      modsTbody.appendChild(tr);
    });
  }

  function syncOnlineSelectionUI(modId) {
    state.selectedOnlineModId = modId;
    onlineTbody?.querySelectorAll("tr[data-online-id]").forEach((row) => {
      row.setAttribute("aria-selected", row.dataset.onlineId === modId ? "true" : "false");
    });
    if (btnOpenModPage) btnOpenModPage.disabled = !modId;
  }

  function renderOnlineModsPane() {
    if (!onlineHintEl || !onlineTbody) return;
    const srv = getActiveModServer();
    const { term } = getModTermInfo(srv);
    const platform = onlinePlatformEl ? onlinePlatformEl.value : "Modrinth";
    const isCurseForge = platform === "CurseForge";

    if (isCurseForge) {
      onlineHintEl.textContent = `CurseForge ${term}搜尋即將推出，敬請期待`;
      if (onlineQueryEl) onlineQueryEl.disabled = true;
      if (onlineSortEl) onlineSortEl.disabled = true;
      if (onlineSearchBtn) onlineSearchBtn.disabled = true;
      if (btnOpenModPage) btnOpenModPage.textContent = "開啟 CurseForge 頁面";
      onlineTbody.innerHTML = `<tr><td colspan="5" class="status-stopped">CurseForge 平台整合正在開發中，請切換回 Modrinth 進行探索。</td></tr>`;
      if (onlineResultHint) onlineResultHint.textContent = "";
      return;
    }

    if (btnOpenModPage) btnOpenModPage.textContent = "開啟 Modrinth 頁面";

    if (onlineQueryEl) onlineQueryEl.disabled = false;
    if (onlineSortEl) onlineSortEl.disabled = false;
    if (onlineSearchBtn) onlineSearchBtn.disabled = false;

    if (!srv) {
      onlineHintEl.textContent = `請先選擇伺服器以篩選相容${term}`;
    } else {
      onlineHintEl.innerHTML = `✓ 已自動依目標伺服器篩選相容${escHtml(term)}：<strong>Minecraft ${escHtml(srv.version)}</strong> ／ <strong>${escHtml(srv.loader)}</strong>（僅從官方 Modrinth CDN 下載並驗證 SHA-512 雜湊）`;
    }

    const q = (onlineQueryEl?.value || "").trim().toLowerCase();
    const sortMode = onlineSortEl ? onlineSortEl.value : "相關性";
    let results = MODRINTH_CATALOG.filter((m) => {
      if (srv && !m.loaders.includes(srv.loader)) return false;
      if (q && !m.name.toLowerCase().includes(q) && !m.desc.toLowerCase().includes(q)) return false;
      return true;
    });
    if (sortMode === "下載量") results.sort((a, b) => b.downloads - a.downloads);
    else if (sortMode === "最新發布") results.sort((a, b) => b.published.localeCompare(a.published));
    else if (sortMode === "最近更新") results.sort((a, b) => b.updated.localeCompare(a.updated));
    else if (sortMode === "名稱") results.sort((a, b) => naturalCompare(a.name, b.name));

    onlineTbody.replaceChildren();
    if (results.length === 0) {
      onlineTbody.innerHTML = `<tr><td colspan="5" class="status-stopped">找不到符合條件的相容${escHtml(term)}</td></tr>`;
    } else {
      results.forEach((m) => {
        const tr = document.createElement("tr");
        tr.dataset.onlineId = m.id;
        tr.setAttribute("aria-selected", state.selectedOnlineModId === m.id ? "true" : "false");
        tr.innerHTML = `<td><strong>${escHtml(m.name)}</strong></td><td>${escHtml(m.author)}</td><td>${escHtml(m.dlText)}</td><td><code>${escHtml(m.latest)}</code></td><td>${escHtml(m.desc)}</td>`;
        const selectOnline = () => syncOnlineSelectionUI(m.id);
        tr.addEventListener("click", selectOnline);
        bindRowKeys(tr, onlineTbody, { select: selectOnline, invoke: () => openModVersionPickerDialog(m) });
        tr.addEventListener("dblclick", () => {
          syncOnlineSelectionUI(m.id);
          openModVersionPickerDialog(m);
        });
        onlineTbody.appendChild(tr);
      });
    }

    const installedMatch = results.find((m) => m.id === state.selectedOnlineModId);
    if (onlineResultHint) onlineResultHint.textContent = `搜尋結果：${results.length} 個相容${term}（按兩下可挑選版本）`;
    if (onlineQueueHint) onlineQueueHint.textContent = `安裝清單：${state.installQueue.length} 個項目`;
    if (btnOpenModPage) btnOpenModPage.disabled = !installedMatch;
    if (btnInstallQueue) btnInstallQueue.disabled = state.installQueue.length === 0;
  }

  function openModVersionPickerDialog(mod) {
    const srv = getActiveModServer();
    if (!mod || !srv) return;
    const { term } = getModTermInfo(srv);
    openModal({
      title: `挑選版本 — ${mod.name}`,
      size: "is-medium",
      render({ body, footer }) {
        body.innerHTML = `
          <p class="winui-sub-label">選擇要安裝的${escHtml(term)}版本（已依 ${escHtml(srv.version)} 與 ${escHtml(srv.loader)} 篩選；會自動規劃必要前置相依）</p>
          <div class="winui-table-scroll">
            <table class="winui-table">
              <thead><tr><th scope="col">版本號碼</th><th scope="col">支援 MC</th><th scope="col">載入器</th><th scope="col">發布時間</th><th scope="col">檔案</th></tr></thead>
              <tbody>
                <tr aria-selected="true"><td><strong>${escHtml(mod.latest)}</strong></td><td>${escHtml(srv.version)}</td><td>${escHtml(srv.loader)}</td><td>2026-11-01</td><td><code>${escHtml(mod.id)}-${escHtml(mod.latest)}.jar</code></td></tr>
              </tbody>
            </table>
          </div>`;

        function enqueueSelected(installNow) {
          if (installNow && srv.running) {
            showInfoBar(`無法安裝${term}`, `請先停止伺服器後再安裝或更新${term}。`, "warn");
            return;
          }
          const localList = getCurrentLocalMods();
          const added = [];
          if (!state.installQueue.some((q) => q.id === mod.id)) {
            state.installQueue.push({
              action: localList.some((x) => x.id === mod.id) ? "更新" : "安裝",
              id: mod.id,
              name: mod.name,
              author: mod.author,
              version: mod.latest,
              fileName: `${mod.id}-${mod.latest}.jar`,
              reason: "使用者手動挑選"
            });
            added.push(mod.name);
          }
          (mod.deps || []).forEach((depId) => {
            const dep = MODRINTH_CATALOG.find((x) => x.id === depId);
            if (dep && !localList.some((l) => l.id === dep.id) && !state.installQueue.some((q) => q.id === dep.id)) {
              state.installQueue.push({
                action: "安裝",
                id: dep.id,
                name: dep.name,
                author: dep.author,
                version: dep.latest,
                fileName: `${dep.id}-${dep.latest}.jar`,
                reason: `${mod.name} 之必要前置${term}`
              });
              added.push(`${dep.name} (前置相依)`);
            }
          });
          closeModal();
          if (installNow) {
            executeInstallQueue();
          } else {
            renderOnlineModsPane();
            showInfoBar("已加入安裝清單", `排入：${added.join("、") || mod.name}`, "info");
          }
        }

        const right = document.createElement("div");
        right.className = "winui-input-row";
        const cBtn = Object.assign(document.createElement("button"), { type: "button", className: "winui-btn", textContent: "取消" });
        cBtn.addEventListener("click", closeModal);
        const qBtn = Object.assign(document.createElement("button"), { type: "button", className: "winui-btn", textContent: "加入安裝清單" });
        qBtn.addEventListener("click", () => enqueueSelected(false));
        const iBtn = Object.assign(document.createElement("button"), { type: "button", className: "winui-btn winui-btn-accent", textContent: "立即安裝" });
        iBtn.addEventListener("click", () => enqueueSelected(true));
        right.append(iBtn, qBtn, cBtn);
        footer.append(document.createElement("span"), right);
      }
    });
  }

  function openInstallQueueDialog() {
    const srv = getActiveModServer();
    const { term } = getModTermInfo(srv);
    openModal({
      title: `待安裝${term}清單`,
      size: "is-medium",
      render({ body, footer }) {
        body.innerHTML = state.installQueue.length === 0
          ? `<div class="winui-empty-state">目前安裝佇列為空，請於線上瀏覽按兩下${escHtml(term)}挑選版本。</div>`
          : `<p class="winui-sub-label">目前已排入安裝佇列的${escHtml(term)}與相依項目如下：</p>
            <div class="winui-table-scroll">
              <table class="winui-table">
                <thead><tr><th scope="col">動作</th><th scope="col">${escHtml(term)}名稱</th><th scope="col">版本</th><th scope="col">檔案名稱</th><th scope="col">原因 / 說明</th></tr></thead>
                <tbody>${state.installQueue
            .map((q) => `<tr><td>${escHtml(q.action)}</td><td>${escHtml(q.name)}</td><td>${escHtml(q.version)}</td><td><code>${escHtml(q.fileName)}</code></td><td>${escHtml(q.reason)}</td></tr>`)
            .join("")}</tbody>
              </table>
            </div>`;

        const clearBtn = Object.assign(document.createElement("button"), { type: "button", className: "winui-btn", textContent: "清空清單" });
        clearBtn.addEventListener("click", () => {
          state.installQueue = [];
          closeModal();
          renderOnlineModsPane();
        });
        const right = document.createElement("div");
        right.className = "winui-input-row";
        const closeBtn = Object.assign(document.createElement("button"), { type: "button", className: "winui-btn", textContent: "關閉" });
        closeBtn.addEventListener("click", closeModal);
        const runBtn = Object.assign(document.createElement("button"), {
          type: "button",
          className: "winui-btn winui-btn-accent",
          textContent: "開始安裝",
          disabled: state.installQueue.length === 0
        });
        runBtn.addEventListener("click", () => {
          if (srv?.running) {
            showInfoBar(`無法安裝${term}`, `請先停止伺服器後再安裝或更新${term}。`, "warn");
            return;
          }
          closeModal();
          executeInstallQueue();
        });
        right.append(runBtn, closeBtn);
        footer.append(clearBtn, right);
      }
    });
  }

  function executeInstallQueue() {
    const srv = getActiveModServer();
    if (!srv || state.installQueue.length === 0) return;
    const { term } = getModTermInfo(srv);
    if (srv.running) {
      showInfoBar(`無法安裝${term}`, `請先停止伺服器後再安裝或更新${term}。`, "warn");
      return;
    }
    const list = getCurrentLocalMods();
    const count = state.installQueue.length;
    state.installQueue.forEach((item) => {
      const existing = list.find((m) => m.id === item.id);
      if (existing) {
        existing.version = item.version;
        existing.latestCompat = item.version;
        existing.fileName = item.fileName;
        existing.modified = nowDateTimeStr();
      } else {
        list.unshift({
          id: item.id,
          name: item.name,
          version: item.version,
          latestCompat: item.version,
          fileName: item.fileName,
          author: item.author,
          loader: srv.loader.toLowerCase(),
          platform: "Modrinth",
          size: "1.1 MB",
          modified: nowDateTimeStr(),
          enabled: true,
          selected: false,
          desc: MODRINTH_CATALOG.find((c) => c.id === item.id)?.desc || `Modrinth 驗證安裝${term}`
        });
      }
    });
    state.installQueue = [];
    renderModsTable();
    renderOnlineModsPane();
    showInfoBar(`${term}安裝完成`, `已驗證 SHA-512 並安裝 ${count} 個項目至「${srv.name}」。`, "success");
  }

  function openExportModListDialog() {
    const { term } = getModTermInfo();
    const list = getCurrentLocalMods();
    if (list.length === 0) {
      showInfoBar("無可匯出項目", `目前伺服器沒有本地${term}。`, "warn");
      return;
    }
    openModal({
      title: "選擇匯出格式",
      render({ body, footer }) {
        body.innerHTML = `
          <p class="winui-sub-label">請選擇欲匯出的${escHtml(term)}清單檔案格式：</p>
          <div class="u-flex u-dir-col u-gap-md">
            <label class="winui-input-row"><input type="radio" name="exp-fmt" value="txt" checked> 純文字格式 (*.txt) — 適合快速檢閱與純文字備份</label>
            <label class="winui-input-row"><input type="radio" name="exp-fmt" value="json"> JSON 格式 (*.json) — 包含完整中繼資料與雜湊值</label>
            <label class="winui-input-row"><input type="radio" name="exp-fmt" value="html"> HTML 網頁報表 (*.html) — 具備視覺樣式之獨立表格</label>
            <label class="winui-input-row"><input type="radio" name="exp-fmt" value="xlsx"> Excel 工作表 (*.xlsx) — 適用於電子試算表軟體</label>
          </div>`;
        const right = document.createElement("div");
        right.className = "winui-input-row";
        const cBtn = Object.assign(document.createElement("button"), { type: "button", className: "winui-btn", textContent: "取消" });
        cBtn.addEventListener("click", closeModal);
        const sBtn = Object.assign(document.createElement("button"), { type: "button", className: "winui-btn winui-btn-accent", textContent: "儲存並匯出" });
        sBtn.addEventListener("click", () => {
          const fmt = body.querySelector('input[name="exp-fmt"]:checked')?.value || "txt";
          closeModal();
          showInfoBar(`${term}清單已匯出`, `已產生 *.${fmt} 報表（共 ${list.length} 個${term}；電子試算表自動套用公式注入防護）。`, "success");
        });
        right.append(sBtn, cBtn);
        footer.append(document.createElement("span"), right);
      }
    });
  }

  function openModUpdatesDialog() {
    const srv = getActiveModServer();
    const { term } = getModTermInfo(srv);
    const selected = getCurrentLocalMods().filter((m) => m.selected);
    const candidates = selected.filter((m) => m.latestCompat && m.latestCompat !== m.version).map((m) => ({ mod: m, checked: true }));
    if (candidates.length === 0) {
      showInfoBar("提示", `檢查完成，選取的 ${selected.length} 個${term}皆為相容最新版本`, "info");
      return;
    }
    openModal({
      title: `發現${term}更新`,
      size: "is-medium",
      render({ body, footer }) {
        body.innerHTML = `
          <p class="winui-sub-label">下列${escHtml(term)}在線上平台上有相容的新版本，請勾選要更新的${escHtml(term)}後點選「立即更新所選${escHtml(term)}」：</p>
          <div class="winui-table-scroll">
            <table class="winui-table">
              <thead><tr><th scope="col">更新</th><th scope="col">${escHtml(term)}名稱</th><th scope="col">目前版本</th><th scope="col">最新版本</th><th scope="col">來源平台</th><th scope="col">新檔案名稱</th></tr></thead>
              <tbody id="dlg-upd-tbody"></tbody>
            </table>
          </div>`;
        const tbody = body.querySelector("#dlg-upd-tbody");

        const toggleAllBtn = Object.assign(document.createElement("button"), {
          type: "button",
          className: "winui-btn",
          textContent: "取消全選"
        });
        const right = document.createElement("div");
        right.className = "winui-input-row";
        const cBtn = Object.assign(document.createElement("button"), { type: "button", className: "winui-btn", textContent: "取消" });
        cBtn.addEventListener("click", closeModal);
        const uBtn = Object.assign(document.createElement("button"), {
          type: "button",
          className: "winui-btn winui-btn-accent",
          textContent: `立即更新所選${term}`
        });

        const syncToggleAllState = () => {
          const allChecked = candidates.every((c) => c.checked);
          const anyChecked = candidates.some((c) => c.checked);
          toggleAllBtn.textContent = allChecked ? "取消全選" : "全選";
          uBtn.disabled = !anyChecked;
        };

        toggleAllBtn.addEventListener("click", () => {
          const next = !candidates.every((c) => c.checked);
          candidates.forEach((c) => {
            c.checked = next;
          });
          tbody.querySelectorAll('input[type="checkbox"]').forEach((cb) => {
            cb.checked = next;
          });
          syncToggleAllState();
        });

        candidates.forEach((c) => {
          const tr = document.createElement("tr");
          const newFile = `${c.mod.id}-${c.mod.latestCompat}.jar`;
          tr.innerHTML = `<td><input type="checkbox" checked aria-label="更新 ${escHtml(c.mod.name)}"></td><td>${escHtml(c.mod.name)}</td><td>${escHtml(c.mod.version)}</td><td class="status-running">${escHtml(c.mod.latestCompat)}</td><td>${escHtml(c.mod.platform)}</td><td><code>${escHtml(newFile)}</code></td>`;
          tr.querySelector("input").addEventListener("change", (e) => {
            c.checked = e.target.checked;
            syncToggleAllState();
          });
          tbody.appendChild(tr);
        });

        uBtn.addEventListener("click", () => {
          if (srv?.running) {
            showInfoBar(`無法更新${term}`, `請先停止伺服器後再安裝或更新${term}。`, "warn");
            return;
          }
          let count = 0;
          candidates.forEach((c) => {
            if (c.checked) {
              c.mod.version = c.mod.latestCompat;
              c.mod.fileName = `${c.mod.id}-${c.mod.latestCompat}.jar`;
              c.mod.modified = nowDateTimeStr();
              count++;
            }
          });
          closeModal();
          renderModsTable();
          showInfoBar(`${term}更新完成`, `已安全下載與更換 ${count} 個${term}。`, "success");
        });
        right.append(uBtn, cBtn);
        footer.append(toggleAllBtn, right);
      }
    });
  }

  if (modsServerSelect) {
    modsServerSelect.addEventListener("change", () => {
      state.selectedOnlineModId = null;
      state.installQueue = [];
      syncModTerms();
      renderModsTable();
      renderOnlineModsPane();
    });
  }
  if (modSearchInput) modSearchInput.addEventListener("input", renderModsTable);
  if (modFilterSelect) modFilterSelect.addEventListener("change", renderModsTable);
  if (onlinePlatformEl) onlinePlatformEl.addEventListener("change", renderOnlineModsPane);
  if (onlineSortEl) onlineSortEl.addEventListener("change", renderOnlineModsPane);
  if (onlineSearchBtn) onlineSearchBtn.addEventListener("click", renderOnlineModsPane);
  if (onlineQueryEl) onlineQueryEl.addEventListener("input", renderOnlineModsPane);
  if (btnViewQueue) btnViewQueue.addEventListener("click", openInstallQueueDialog);
  if (btnClearQueue) {
    btnClearQueue.addEventListener("click", () => {
      state.installQueue = [];
      renderOnlineModsPane();
      showInfoBar("已清空安裝清單", "待安裝佇列已清除。", "info");
    });
  }
  if (btnInstallQueue) btnInstallQueue.addEventListener("click", executeInstallQueue);
  if (btnOpenModPage) {
    btnOpenModPage.addEventListener("click", () => {
      const mod = MODRINTH_CATALOG.find((m) => m.id === state.selectedOnlineModId);
      if (mod) {
        const seg = getActiveModServer()?.loader === "Paper" ? "plugin" : "mod";
        showInfoBar("前往外部專案頁", `https://modrinth.com/${seg}/${mod.id}`, "info");
      }
    });
  }

  const activateModTab = (tab) => {
    const isLocal = tab.dataset.modTab === "local";
    syncTabs(modTabs, tab);
    if (modsLocalPane) modsLocalPane.hidden = !isLocal;
    if (modsOnlinePane) modsOnlinePane.hidden = isLocal;
    if (!isLocal) renderOnlineModsPane();
  };
  initTabList(modTabs, activateModTab);
  syncTabs(modTabs, modTabs[0]);
  modTabs.forEach((tab) => tab.addEventListener("click", () => activateModTab(tab)));

  // =====================================================
  // Page 4: AboutPreferencesView
  // =====================================================
  const simThemeSelect = document.getElementById("sim-internal-theme");
  const accentPicker = document.getElementById("sim-accent-picker");
  const accentLabel = document.getElementById("sim-accent-label");
  const resetAccentBtn = document.getElementById("sim-reset-accent-btn");
  const autoUpdateCb = document.getElementById("sim-pref-autoupdate");
  const checkUpdateBtn = document.getElementById("sim-check-update-btn");
  const soundEffectsCb = document.getElementById("sim-pref-sound");
  const autoBackupCb = document.getElementById("sim-pref-autobackup");
  const retentionInput = document.getElementById("sim-pref-retention");

  function isLightAccentHex(hex) {
    const m = /^#?([0-9a-f]{6})$/i.exec(hex);
    if (!m) return false;
    const n = parseInt(m[1], 16);
    const channels = [(n >> 16) & 255, (n >> 8) & 255, n & 255].map((v) => {
      const s = v / 255;
      return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
    });
    const luminance = 0.2126 * channels[0] + 0.7152 * channels[1] + 0.0722 * channels[2];
    return luminance > 0.36;
  }

  function applySimAccent(hex, isCustom = true) {
    state.prefs.accent = hex;
    state.prefs.isCustomAccent = isCustom;
    if (isCustom) {
      app.style.setProperty("--w-accent", hex);
      app.style.setProperty("--w-on-accent", isLightAccentHex(hex) ? "#001b33" : "#ffffff");
    } else {
      app.style.removeProperty("--w-accent");
      app.style.removeProperty("--w-on-accent");
    }
    if (accentPicker) accentPicker.value = hex.toLowerCase();
    if (accentLabel) {
      accentLabel.textContent = isCustom
        ? `自訂顏色：${hex.toUpperCase()}`
        : "使用 Windows 系統強調色（預設）";
    }
    if (resetAccentBtn) {
      resetAccentBtn.disabled = !isCustom;
    }
  }

  function applySimTheme(mode) {
    state.prefs.theme = mode;
    app.setAttribute("data-winui-theme", mode);
    if (simThemeSelect) simThemeSelect.value = mode;
  }

  if (simThemeSelect) {
    simThemeSelect.addEventListener("change", () => {
      applySimTheme(simThemeSelect.value);
    });
  }
  const accentFlyout = document.getElementById("sim-accent-flyout");
  if (accentFlyout && accentPicker) {
    // 開啟時帶入目前顏色；只有按「套用」才變更，取消或點外面關閉都不變
    accentFlyout.addEventListener("toggle", (e) => {
      if (e.newState === "open") accentPicker.value = state.prefs.accent.toLowerCase();
    });
    document.getElementById("sim-accent-apply")?.addEventListener("click", () => {
      applySimAccent(accentPicker.value, true);
      accentFlyout.hidePopover();
    });
    document.getElementById("sim-accent-cancel")?.addEventListener("click", () => accentFlyout.hidePopover());
  }
  if (autoUpdateCb && checkUpdateBtn) {
    autoUpdateCb.addEventListener("change", () => {
      state.prefs.autoUpdate = autoUpdateCb.checked;
      // 真實 XAML InverseBoolToVisibilityConverter：關閉自動檢查更新時才顯示手動按鈕
      checkUpdateBtn.hidden = state.prefs.autoUpdate;
    });
    checkUpdateBtn.addEventListener("click", () => {
      showInfoBar("提示", `目前已是最新版本（${document.querySelector(".brand-version")?.textContent ?? ""}）`, "info");
    });
  }
  if (soundEffectsCb) {
    soundEffectsCb.checked = state.prefs.soundEffects;
    soundEffectsCb.addEventListener("change", () => {
      state.prefs.soundEffects = soundEffectsCb.checked;
    });
  }
  if (autoBackupCb) {
    autoBackupCb.addEventListener("change", () => {
      state.prefs.autoBackupBeforeStart = autoBackupCb.checked;
    });
  }
  if (retentionInput) {
    retentionInput.addEventListener("change", () => {
      const val = Number.parseInt(retentionInput.value, 10);
      const clamped = Number.isNaN(val) ? 10 : Math.min(100, Math.max(1, val));
      retentionInput.value = String(clamped);
      state.prefs.retention = clamped;
    });
  }

  // =====================================================
  // Global Navigation, Sort, Modal & Action Wiring
  // =====================================================
  navButtons.forEach((btn) => {
    btn.addEventListener("click", () => {
      if (btn.dataset.simNav) switchPage(btn.dataset.simNav);
    });
  });
  quickModalBtns.forEach((btn) => {
    btn.addEventListener("click", () => {
      const m = btn.dataset.simOpenModal;
      const srv = ensureSelectedServerForModal(m === "players");
      if (!srv) {
        showInfoBar("沒有可用伺服器", "請先於建立伺服器頁面新增一台伺服器。", "warn");
        return;
      }
      if (m === "monitor") openServerMonitorWindow(srv);
      else if (m === "players") openPlayerManagementDialog(srv);
      else if (m === "properties") openServerPropertiesDialog(srv);
    });
  });

  if (toggleRunBtn) {
    toggleRunBtn.addEventListener("click", () => {
      const srv = getSelectedServer();
      if (srv) handleStartOrStopServer(srv, !srv.running);
    });
  }

  document.querySelectorAll("[data-sort-table]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const tbl = btn.dataset.sortTable;
      const key = btn.dataset.sortKey;
      const cur = state.sortState[tbl];
      if (!cur) return;
      if (cur.key === key) cur.dir = cur.dir === "asc" ? "desc" : "asc";
      else {
        cur.key = key;
        cur.dir = "asc";
      }
      if (tbl === "servers") renderServerTable();
      else if (tbl === "localMods") renderModsTable();
    });
  });

  // 右鍵選單開啟時的 Esc 由 popover 原生處理，其餘才關閉模擬視窗；F5 重新整理、Ctrl+F 移至搜尋框，限目前視窗內可見元素
  app.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && state.activeModal && !state.activeModal.locked && !contextMenu.matches(":popover-open")) {
      e.preventDefault();
      closeModal();
      return;
    }
    const isF5 = e.key === "F5";
    const isCtrlF = (e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f";
    if (!isF5 && !isCtrlF) return;
    const scope = state.activeModal ? modalDialog : app;
    const target = [...scope.querySelectorAll(isF5 ? "[data-sim-f5]:not([disabled])" : 'input[type="search"]:not([disabled])')]
      .find((el) => el.offsetParent !== null);
    if (!target) return;
    e.preventDefault();
    if (isF5) target.click();
    else {
      target.focus();
      target.select();
    }
  });

  document.querySelectorAll("[data-sim-action]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const action = btn.dataset.simAction;
      const srv = getSelectedServer();

      switch (action) {
        case "open-import-dialog":
          openImportServerDialog();
          break;
        case "open-java-dialog":
          openManageJavaDialog();
          break;
        case "open-jvm-dialog":
          openJvmArgsDialog();
          break;
        case "folder-toast":
          showInfoBar("開啟伺服器主目錄", `目標路徑：${state.serversRoot}`, "info");
          break;
        case "open-server-folder":
          if (srv) showInfoBar("開啟資料夾", `目標路徑：${state.serversRoot}\\${srv.relPath}`, "info");
          break;
        case "detect-toast":
          if (manageStatusEl) manageStatusEl.textContent = `掃描完成：共偵測 ${state.servers.length} 台有效伺服器`;
          showInfoBar("偵測現有伺服器", `已於 ${state.serversRoot} 掃描並驗證 ${state.servers.length} 台伺服器核心檔案。`, "success");
          break;
        case "refresh-toast":
          renderServerTable();
          renderServerDetails();
          showInfoBar("已重新整理", "已同步更新伺服器清單與目錄大小。", "info");
          break;
        case "change-root": {
          if (state.servers.some((s) => s.running)) {
            showInfoBar("無法修改路徑", "目前有伺服器正在執行中，請先停止伺服器後再修改存放路徑。", "warn");
            return;
          }
          const nextRoot = state.serversRoot === "C:\\Minecraft\\servers" ? "D:\\Games\\Minecraft\\servers" : "C:\\Minecraft\\servers";
          const decision = await showConfirmDialog({
            title: "是否遷移伺服器資料",
            message: `偵測到原路徑已有存放伺服器：\n${state.serversRoot}\n\n是否要將存放資料遷移至新路徑？\n${nextRoot}\n\n• 是，遷移資料：將所有資料搬移至空資料夾\n• 否，僅改設定：保留原處資料，直接更新路徑設定`,
            primaryText: "是，遷移資料",
            secondaryText: "否，僅改設定",
            closeText: "取消"
          });
          if (decision === null) return;
          state.serversRoot = nextRoot;
          renderServerTable();
          renderServerDetails();
          const restartNow = await showConfirmDialog({
            title: decision ? "已遷移並更新存放路徑" : "已僅更新存放路徑設定",
            message: `伺服器偵測路徑已改為：\n${nextRoot}\n\n必須重新啟動應用程式才能完整套用新路徑設定，是否立即重新啟動？`,
            primaryText: "立即重新啟動",
            closeText: "稍後"
          });
          if (restartNow) {
            showInfoBar("重新啟動模擬", "已套用新存放路徑並重新載入伺服器偵測目錄。", "success");
          } else {
            showInfoBar("路徑設定已儲存", "將於下次啟動應用程式時完整套用新存放路徑。", "info");
          }
          break;
        }
        case "open-monitor":
          if (srv) openServerMonitorWindow(srv);
          break;
        case "open-properties":
          if (srv) openServerPropertiesDialog(srv);
          break;
        case "open-players":
          if (srv) openPlayerManagementDialog(srv);
          break;
        case "backup-now":
          handleBackupServer(srv);
          break;
        case "open-restore":
          openRestoreBackupDialog(srv);
          break;
        case "delete-server":
          if (!srv) return;
          if (srv.running) {
            showInfoBar("無法刪除", `伺服器「${srv.name}」正在執行中，請先停止後再刪除。`, "warn");
            return;
          }
          {
            const backupCount = srv.backups.length;
            const decision = backupCount > 0
              ? await showConfirmDialog({
                title: "刪除伺服器",
                message: `確定要刪除伺服器「${srv.name}」嗎？\n\n這將永久刪除伺服器檔案，無法復原！\n\n偵測到此伺服器有 ${backupCount} 個外部備份檔案，是否一併刪除？`,
                primaryText: "連同備份一併刪除",
                primaryDanger: true,
                secondaryText: "僅刪除伺服器",
                closeText: "取消"
              })
              : await showConfirmDialog({
                title: "刪除伺服器",
                message: `確定要刪除伺服器「${srv.name}」嗎？\n\n這將永久刪除伺服器檔案，無法復原！`,
                primaryText: "確定刪除",
                primaryDanger: true
              });
            if (decision === null) return;
            backupSchedules.delete(srv.id);
            delete state.modsByServer[srv.name];
            state.servers = state.servers.filter((s) => s.id !== srv.id);
            state.selectedServerId = null;
            updateRunningBadge();
            renderServerTable();
            renderServerDetails();
            const desc = decision === true && backupCount > 0
              ? `已刪除「${srv.name}」並移除 ${backupCount} 份外部備份。`
              : `已刪除伺服器「${srv.name}」。`;
            showInfoBar("已刪除伺服器", desc, "info");
          }
          break;
        case "refresh-mod-servers":
          syncModServerOptions();
          renderModsTable();
          showInfoBar("伺服器清單已更新", "僅列出 Paper、Fabric、Quilt、Forge 與 NeoForge 伺服器。", "info");
          break;
        case "mod-import": {
          const targetSrv = getActiveModServer();
          if (!targetSrv) return;
          const { isPaper, term, folder } = getModTermInfo(targetSrv);
          const mods = getCurrentLocalMods();
          const sample = isPaper
            ? {
              id: "vault",
              name: "Vault",
              version: "1.7.3",
              latestCompat: "1.7.3",
              fileName: "Vault-1.7.3.jar",
              author: "MilkBowl",
              desc: "由本機 .jar 檔匯入的經濟與權限橋接外掛"
            }
            : {
              id: "architectury",
              name: "Architectury API",
              version: "13.0.8",
              latestCompat: "13.0.8",
              fileName: `architectury-13.0.8-${targetSrv.loader.toLowerCase()}.jar`,
              author: "shedaniel",
              desc: "由本機 .jar 檔匯入的跨平台模組相依函式庫"
            };
          if (!mods.some((m) => m.id === sample.id)) {
            mods.unshift({
              id: sample.id,
              name: sample.name,
              version: sample.version,
              latestCompat: sample.latestCompat,
              fileName: sample.fileName,
              author: sample.author,
              loader: targetSrv.loader.toLowerCase(),
              platform: "Local",
              size: "590 KB",
              modified: nowDateTimeStr(),
              enabled: true,
              selected: false,
              desc: sample.desc
            });
          }
          renderModsTable();
          showInfoBar(`匯入${term}完成`, `已複製 .jar 至「${targetSrv.name}」${folder} 資料夾並完成掃描。`, "success");
          break;
        }
        case "mod-refresh": {
          const { term } = getModTermInfo();
          renderModsTable();
          showInfoBar(`已重新整理${term}清單`, "已依據檔案大小與修改時間更新快取索引。", "info");
          break;
        }
        case "mod-select-all": {
          const mods = getVisibleLocalMods();
          const allSelected = mods.length > 0 && mods.every((m) => m.selected);
          mods.forEach((m) => {
            m.selected = !allSelected;
          });
          renderModsTable();
          break;
        }
        case "mod-batch-toggle": {
          const { term } = getModTermInfo();
          const targets = getVisibleLocalMods().filter((m) => m.selected);
          if (targets.length < 2) {
            showInfoBar("選取數量不足", `批次切換功能需選取至少 2 個${term}。`, "warn");
            return;
          }
          targets.forEach((m) => {
            m.enabled = !m.enabled;
            m.fileName = m.enabled
              ? m.fileName.replace(/\.jar\.disabled$/i, ".jar")
              : m.fileName.endsWith(".jar")
                ? `${m.fileName}.disabled`
                : m.fileName;
          });
          renderModsTable();
          showInfoBar("批次切換完成", `已反轉 ${targets.length} 個選取${term}的啟用狀態。`, "success");
          break;
        }
        case "mod-open-folder": {
          const { term, folder } = getModTermInfo();
          showInfoBar(`開啟${term}資料夾`, `${state.serversRoot}\\${getActiveModServer()?.name || ""}\\${folder}`, "info");
          break;
        }
        case "mod-delete": {
          const { term } = getModTermInfo();
          const mods = getCurrentLocalMods();
          const targets = getVisibleLocalMods().filter((m) => m.selected);
          if (targets.length === 0) return;
          const ok = await showConfirmDialog({
            title: `確認刪除選取${term}`,
            message: `確定要從伺服器中移除選取的 ${targets.length} 個${term}檔案嗎？`,
            primaryText: "刪除",
            primaryDanger: true
          });
          if (ok) {
            const targetSrv = getActiveModServer();
            if (targetSrv) {
              state.modsByServer[targetSrv.name] = mods.filter((m) => !targets.includes(m));
            }
            renderModsTable();
            showInfoBar(`已刪除選取${term}`, `共移除 ${targets.length} 個${term}檔案。`, "info");
          }
          break;
        }
        case "mod-check-update":
          openModUpdatesDialog();
          break;
        case "mod-export":
          openExportModListDialog();
          break;
        case "reset-window-size": {
          const ok = await showConfirmDialog({
            title: "確認重設視窗大小",
            message: "確定要將主視窗大小與位置重設為預設值嗎？",
            primaryText: "確定"
          });
          if (!ok) return;
          showInfoBar("已重設視窗大小", "主視窗大小與位置已重設為預設值。", "info");
          break;
        }
        case "reset-accent-color":
          applySimAccent("#005FB8", false);
          showInfoBar("已重設為系統強調色", "色彩覆蓋已清除並恢復系統預設值。", "info");
          break;
        case "restore-all-defaults": {
          const ok = await showConfirmDialog({
            title: "確認還原預設",
            message: "確定要將所有偏好設定還原為原廠預設值嗎？",
            primaryText: "確定",
            primaryDanger: true
          });
          if (!ok) return;
          applySimTheme("system");
          applySimAccent("#005FB8", false);
          state.prefs.autoUpdate = true;
          state.prefs.soundEffects = true;
          state.prefs.autoBackupBeforeStart = false;
          state.prefs.retention = 10;
          if (autoUpdateCb) autoUpdateCb.checked = true;
          if (checkUpdateBtn) checkUpdateBtn.hidden = true;
          if (soundEffectsCb) soundEffectsCb.checked = true;
          if (autoBackupCb) autoBackupCb.checked = false;
          if (retentionInput) retentionInput.value = "10";
          break;
        }
        default:
          break;
      }
    });
  });

  // 初始化為真實啟動頁面「建立伺服器」與預設系統主題
  applySimTheme("system");
  applySimAccent("#005FB8", false);
  syncCreateFormState();
  updateRunningBadge();
  state.servers.forEach(syncBackupSchedule);
  switchPage("create");
}

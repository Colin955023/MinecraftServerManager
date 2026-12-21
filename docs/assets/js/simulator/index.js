// v3.0.0 Rust + Slint 互動模擬器（對齊實機 7 頁、子頁籤與 AppTheme 配色）

const JAVA_MAP = { "1.21.4": 21, "1.21.1": 21, "1.20.4": 17, "1.16.5": 8 };

const MODRINTH_ITEMS = [
  { id: "fabric-api", name: "Fabric API", author: "modmuss50", version: "0.115.1+1.21.4", downloads: "95.4M", loaders: ["Fabric", "Quilt"], desc: "大多數 Fabric 模組所需的基礎 API。" },
  { id: "lithium", name: "Lithium", author: "jellysquid3", version: "0.14.2+mc1.21.4", downloads: "24.8M", loaders: ["Fabric", "Quilt", "NeoForge"], desc: "不改變原版機制的伺服器效能最佳化。" },
  { id: "spark", name: "spark", author: "lucko", version: "1.10.109", downloads: "18.1M", loaders: ["Paper", "Fabric", "Forge", "NeoForge"], desc: "即時 TPS、CPU 與記憶體剖析工具。" },
  { id: "luckperms", name: "LuckPerms", author: "Luck", version: "5.4.150", downloads: "31.2M", loaders: ["Paper", "Fabric", "Forge", "NeoForge"], desc: "進階權限與群組管理外掛。" },
  { id: "chunky", name: "Chunky", author: "pop4959", version: "1.4.28", downloads: "12.6M", loaders: ["Paper", "Fabric", "Forge", "NeoForge"], desc: "高效率預先載入世界區塊工具。" },
];

const ADVANCED_PROPS = [
  { key: "spawn-protection", cat: "世界設定", val: "16", desc: "重生點保護半徑（方塊數）" },
  { key: "enable-rcon", cat: "遠端與進階", val: "false", desc: "啟用遠端 RCON 管理連線" },
  { key: "max-tick-time", cat: "遠端與進階", val: "60000", desc: "單一 tick 逾時自動中止毫秒數" },
  { key: "network-compression-threshold", cat: "網路與安全", val: "256", desc: "封包壓縮門檻（bytes）" },
  { key: "enforce-secure-profile", cat: "網路與安全", val: "true", desc: "要求玩家具備 Mojang 簽章聊天憑證" },
];

const ACCENT_SWATCHES = [
  { hex: "#0078D4", label: "經典藍" },
  { hex: "#107C41", label: "翡翠綠" },
  { hex: "#6B4EFF", label: "靛紫" },
  { hex: "#D97706", label: "琥珀橘" },
  { hex: "#D13438", label: "珊瑚紅" },
  { hex: "#008272", label: "青藍" },
];

const escapeHtml = (s) =>
  String(s ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");

export function initSimulator() {
  const root = document.getElementById("sim-app");
  if (!root) return;

  const state = {
    page: "manage",
    selected: "Survival-Paper",
    manageTab: "basic",
    propsRaw: false,
    monTab: "console",
    modsTab: "local",
    modsFilter: "",
    modsStatus: "all",
    modrinthQuery: "",
    importKind: "folder",
    importMode: "copy",
    ipVisible: false,
    consoleFont: 12,
    consoleLevel: "all",
    consoleKeyword: "",
    selectedBackup: "Survival-Paper_2026-12-21_1200.zip",
    selectedCrash: "",
    rootDir: "C:\\Users\\Colin\\Downloads\\MinecraftServers",
    accent: "#0078D4",
    soundEnabled: true,
    autoUpdate: true,
    autoBackup: false,
    retention: "10",
    servers: [
      {
        name: "Survival-Paper",
        loader: "Paper",
        mc: "1.21.4",
        ramMax: 4096,
        ramMin: 2048,
        running: true,
        java: "Java 21 已就緒",
        javaReady: true,
        javaPath: "C:\\Program Files\\Eclipse Adoptium\\jdk-21.0.5\\bin\\java.exe",
        backupPath: "",
        jvmArgs: "",
        useRecJvm: true,
        size: "1.42 GB",
        port: 25565,
        schedule: 0,
        props: {
          "server-port": "25565",
          "max-players": "20",
          gamemode: "0",
          difficulty: "2",
          motd: "A Minecraft Server",
          "view-distance": "10",
          "simulation-distance": "10",
          "level-name": "world",
          "level-seed": "",
          "online-mode": true,
          "white-list": false,
          pvp: true,
          "allow-flight": false,
          "enable-command-block": false,
          hardcore: false,
        },
        backups: ["Survival-Paper_2026-12-21_1200.zip", "Survival-Paper_2026-12-20_2300.zip"],
        ops: ["Colin955023"],
        whitelist: ["Colin955023", "Alex_TW"],
        banned: [],
        bannedIps: [],
        roster: [
          { name: "Colin955023", online: true, op: true },
          { name: "Alex_TW", online: true, op: false },
          { name: "Steve_Guest", online: false, op: false },
        ],
        crashes: [],
        logs: [
          { tag: "INFO", sev: "info", text: "Starting minecraft server version 1.21.4" },
          { tag: "INFO", sev: "info", text: "Preparing level \"world\"" },
          { tag: "WARN", sev: "warn", text: "Can't keep up! Is the server overloaded? Running 2048ms behind" },
          { tag: "INFO", sev: "info", text: "Done (4.122s)! For help, type \"help\"" },
          { tag: "INFO", sev: "info", text: "Colin955023 joined the game" },
        ],
        mods: [
          { file: "LuckPerms-Bukkit-5.4.150.jar", name: "LuckPerms", id: "luckperms", ver: "5.4.150", loader: "Paper", size: "1.4 MB", author: "Luck", enabled: true, selected: false },
          { file: "spark-1.10.109-bukkit.jar", name: "spark", id: "spark", ver: "1.10.109", loader: "Paper", size: "4.1 MB", author: "lucko", enabled: true, selected: false },
          { file: "Chunky-1.4.28.jar.disabled", name: "Chunky", id: "chunky", ver: "1.4.28", loader: "Paper", size: "0.3 MB", author: "pop4959", enabled: false, selected: false },
        ],
      },
      {
        name: "Modded-Fabric",
        loader: "Fabric",
        mc: "1.21.1",
        ramMax: 6144,
        ramMin: 2048,
        running: false,
        java: "Java 21 已就緒",
        javaReady: true,
        javaPath: "C:\\Program Files\\Eclipse Adoptium\\jdk-21.0.5\\bin\\java.exe",
        backupPath: "",
        jvmArgs: "",
        useRecJvm: true,
        size: "892 MB",
        port: 25566,
        schedule: 3,
        props: {
          "server-port": "25566",
          "max-players": "10",
          gamemode: "0",
          difficulty: "3",
          motd: "Fabric Modded Server",
          "view-distance": "12",
          "simulation-distance": "8",
          "level-name": "world",
          "level-seed": "",
          "online-mode": true,
          "white-list": true,
          pvp: false,
          "allow-flight": true,
          "enable-command-block": false,
          hardcore: false,
        },
        backups: ["Modded-Fabric_2026-12-19_2130.zip"],
        ops: ["Colin955023"],
        whitelist: ["Colin955023"],
        banned: [],
        bannedIps: [],
        roster: [{ name: "Colin955023", online: false, op: true }],
        crashes: [{ file: "crash-2026-12-18_22.14.09-server.txt", size: "18.4 KB", content: "---- Minecraft Crash Report ----\nTime: 2026-12-18 22:14:09\nDescription: Exception in server tick loop\n\njava.lang.OutOfMemoryError: Java heap space" }],
        logs: [{ tag: "SYS", sev: "sys", text: "伺服器目前未啟動（檢視最近日誌與崩潰報告）" }],
        mods: [
          { file: "fabric-api-0.115.1+1.21.1.jar", name: "Fabric API", id: "fabric-api", ver: "0.115.1", loader: "Fabric", size: "2.3 MB", author: "modmuss50", enabled: true, selected: false },
          { file: "lithium-fabric-0.13.1.jar", name: "Lithium", id: "lithium", ver: "0.13.1", loader: "Fabric", size: "0.8 MB", author: "jellysquid3", enabled: true, selected: false },
        ],
      },
    ],
    queue: [],
    javaItems: [
      { major: "Java 21", arch: "x64", vendor: "Eclipse Adoptium", ver: "21.0.5+11-LTS", path: "C:\\Program Files\\Eclipse Adoptium\\jdk-21.0.5\\bin\\java.exe" },
      { major: "Java 17", arch: "x64", vendor: "Microsoft", ver: "17.0.13+11-LTS", path: "C:\\Program Files\\Microsoft\\jdk-17.0.13\\bin\\java.exe" },
    ],
  };

  let toastTimer = null;
  function toast(title, msg, level = "info") {
    const host = document.getElementById("sim-toast-host");
    if (!host) return;
    clearTimeout(toastTimer);
    const el = document.createElement("div");
    el.className = "sim-toast";
    el.dataset.level = level;
    el.innerHTML = `<strong>${escapeHtml(title)}</strong> ${escapeHtml(msg)}`;
    host.replaceChildren(el);
    toastTimer = setTimeout(() => host.replaceChildren(), 3000);
  }

  function runBusy(label, done) {
    const box = document.getElementById("sim-busy-box");
    const txt = document.getElementById("sim-busy-text");
    const bar = document.getElementById("sim-busy-bar");
    if (!box || !txt || !bar) { done(); return; }
    box.hidden = false;
    let pct = 18;
    const tick = () => {
      txt.textContent = `處理中（${pct}%）：${label}`;
      bar.style.width = `${pct}%`;
      if (pct >= 100) {
        setTimeout(() => { box.hidden = true; done(); }, 180);
        return;
      }
      pct = Math.min(100, pct + 28);
      setTimeout(tick, 140);
    };
    tick();
  }

  const cur = () => state.servers.find((s) => s.name === state.selected) ?? state.servers[0];
  const jvmPreview = (mc) =>
    (JAVA_MAP[mc] ?? 21) >= 21
      ? "-XX:+UseZGC -XX:+ZGenerational"
      : "-XX:+UseG1GC -XX:MaxGCPauseMillis=200";

  function setPage(page) {
    state.page = page;
    root.querySelectorAll("[data-sim-page]").forEach((el) => {
      el.hidden = el.dataset.simPage !== page;
    });
    root.querySelectorAll("[data-sim-nav]").forEach((btn) => {
      if (btn.dataset.simNav === page) btn.setAttribute("aria-current", "page");
      else btn.removeAttribute("aria-current");
    });
    render();
  }

  function renderStats() {
    const runCount = state.servers.filter((s) => s.running).length;
    const totalEl = document.getElementById("sim-stat-total");
    const runEl = document.getElementById("sim-stat-running");
    const rootEl = document.getElementById("sim-stat-root");
    const badge = document.getElementById("sim-running-badge");
    if (totalEl) totalEl.textContent = String(state.servers.length);
    if (runEl) {
      runEl.textContent = String(runCount);
      runEl.classList.toggle("is-success", runCount > 0);
    }
    if (rootEl) rootEl.textContent = state.rootDir;
    if (badge) {
      badge.textContent = String(runCount);
      badge.hidden = runCount === 0;
    }
    root.querySelectorAll("[data-sim-root-text]").forEach((el) => { el.textContent = state.rootDir; });
  }

  function renderServerList() {
    const box = document.getElementById("sim-server-list");
    if (!box) return;
    box.innerHTML = state.servers.map((s) => `
      <div class="sim-item-row is-clickable${s.name === state.selected ? " is-selected" : ""}" data-srv-select="${escapeHtml(s.name)}">
        <div class="sim-item-main">
          <div class="sim-item-title-row">
            <span class="sim-item-name">${escapeHtml(s.name)}</span>
            <span class="${s.running ? "sim-status-on" : "sim-status-off"}">${s.running ? "● 執行中" : "○ 已停止"}</span>
            <span class="sim-meta">結構完整</span>
            <span class="sim-meta">${escapeHtml(s.java)}</span>
          </div>
          <div class="sim-meta">${escapeHtml(s.loader)}  ｜  MC ${escapeHtml(s.mc)}  ｜  RAM ${s.ramMax} MB  ｜  容量 ${escapeHtml(s.size)}</div>
        </div>
        <div class="sim-row-nowrap">
          <button type="button" class="sim-btn${s.running ? " sim-btn-accent" : ""}" data-srv-mon="${escapeHtml(s.name)}">監控</button>
          <button type="button" class="sim-btn" data-srv-redetect="${escapeHtml(s.name)}">重新偵測</button>
          <button type="button" class="sim-btn" data-srv-dir="${escapeHtml(s.name)}">開啟目錄</button>
        </div>
      </div>`).join("");

    box.querySelectorAll("[data-srv-select]").forEach((row) => {
      row.addEventListener("click", (e) => {
        if (e.target.closest("button")) return;
        state.selected = row.dataset.srvSelect;
        state.selectedBackup = cur()?.backups[0] ?? "";
        render();
      });
      row.addEventListener("dblclick", (e) => {
        if (e.target.closest("button")) return;
        state.selected = row.dataset.srvSelect;
        setPage("monitor");
      });
    });
    box.querySelectorAll("[data-srv-mon]").forEach((b) =>
      b.addEventListener("click", () => { state.selected = b.dataset.srvMon; setPage("monitor"); })
    );
    box.querySelectorAll("[data-srv-redetect]").forEach((b) =>
      b.addEventListener("click", () => toast("重新偵測完成", `已更新 ${b.dataset.srvRedetect} 完整性與 Java 狀態`, "info"))
    );
    box.querySelectorAll("[data-srv-dir]").forEach((b) =>
      b.addEventListener("click", () => toast("開啟目錄", `${state.rootDir}\\servers\\${b.dataset.srvDir}`, "info"))
    );
  }

  function renderManageDetail() {
    const s = cur();
    if (!s) return;
    document.getElementById("sim-detail-title").textContent = `伺服器設定：${s.name}`;
    document.getElementById("sim-detail-subtitle").textContent = `${s.running ? "執行中" : "已停止"}  ｜  ${state.rootDir}\\servers\\${s.name}`;
    root.querySelectorAll("[data-sim-mtab]").forEach((b) => {
      b.classList.toggle("sim-btn-accent", b.dataset.simMtab === state.manageTab);
      b.setAttribute("aria-selected", String(b.dataset.simMtab === state.manageTab));
    });

    const body = document.getElementById("sim-manage-body");
    if (!body) return;

    if (state.manageTab === "basic") {
      body.innerHTML = `
        <div class="sim-grid-2">
          <div class="sim-field"><label class="sim-label">最大記憶體（MB）</label><input class="sim-input" id="sm-ram-max" type="text" value="${s.ramMax}"></div>
          <div class="sim-field"><label class="sim-label">最小記憶體（MB，選填）</label><input class="sim-input" id="sm-ram-min" type="text" value="${s.ramMin}"></div>
        </div>
        <div class="sim-grid-2">
          <div class="sim-field">
            <label class="sim-label">自訂 Java 路徑（選填）</label>
            <div class="sim-row-nowrap"><input class="sim-input sim-grow" id="sm-java" type="text" value="${escapeHtml(s.javaPath)}"><button type="button" class="sim-btn" id="sm-java-auto">自動偵測</button><button type="button" class="sim-btn" id="sm-java-browse">瀏覽...</button></div>
          </div>
          <div class="sim-field">
            <label class="sim-label">外部備份目錄（選填）</label>
            <div class="sim-row-nowrap"><input class="sim-input sim-grow" id="sm-backup" type="text" placeholder="未指定則使用預設 backups/" value="${escapeHtml(s.backupPath)}"><button type="button" class="sim-btn" id="sm-backup-browse">瀏覽...</button></div>
          </div>
        </div>
        <label class="sim-switch"><input type="checkbox" id="sm-rec-jvm"${s.useRecJvm ? " checked" : ""}><span>${s.useRecJvm ? "已啟用內建推薦 JVM 最佳化參數（依 Java 版本自動判定 ZGC / G1GC）" : "已停用內建推薦 JVM 參數（僅使用下方自訂參數）"}</span></label>
        ${s.useRecJvm ? `<div class="sim-jvm-preview">${jvmPreview(s.mc)}</div>` : ""}
        <div class="sim-field"><label class="sim-label">自訂額外 JVM 參數（選填）</label><input class="sim-input" id="sm-jvm-args" type="text" placeholder="例如：-Dfile.encoding=UTF-8" value="${escapeHtml(s.jvmArgs)}"></div>
        <div class="sim-row-between">
          <div class="sim-row">
            <button type="button" class="sim-btn sim-btn-accent" id="sm-save">儲存設定</button>
            <button type="button" class="sim-btn" id="sm-open-mon">開啟監控</button>
            <button type="button" class="sim-btn" id="sm-open-dir">開啟伺服器目錄</button>
          </div>
          <div class="sim-row">
            <label class="sim-switch"><input type="checkbox" id="sm-del-files"><span>僅移除清單登記</span></label>
            <button type="button" class="sim-btn sim-btn-danger" id="sm-del">刪除伺服器</button>
          </div>
        </div>`;
      body.querySelector("#sm-rec-jvm")?.addEventListener("change", (e) => { s.useRecJvm = e.target.checked; renderManageDetail(); });
      body.querySelector("#sm-save")?.addEventListener("click", () => {
        s.ramMax = Number(body.querySelector("#sm-ram-max").value) || s.ramMax;
        s.ramMin = Number(body.querySelector("#sm-ram-min").value) || s.ramMin;
        s.javaPath = body.querySelector("#sm-java").value;
        s.backupPath = body.querySelector("#sm-backup").value;
        s.jvmArgs = body.querySelector("#sm-jvm-args").value;
        toast("已儲存設定", `已更新 ${s.name} 的記憶體與啟動設定`, "success");
        renderServerList();
      });
      body.querySelector("#sm-open-mon")?.addEventListener("click", () => setPage("monitor"));
      body.querySelector("#sm-open-dir")?.addEventListener("click", () => toast("開啟目錄", `${state.rootDir}\\servers\\${s.name}`, "info"));
      body.querySelector("#sm-java-auto")?.addEventListener("click", () => toast("自動偵測完成", `已匹配 ${s.java}`, "info"));
      body.querySelector("#sm-java-browse")?.addEventListener("click", () => toast("模擬瀏覽", "實機將開啟 Windows 檔案選取器（java.exe）", "info"));
      body.querySelector("#sm-backup-browse")?.addEventListener("click", () => toast("模擬瀏覽", "實機將開啟 Windows 資料夾選取器", "info"));
      body.querySelector("#sm-del")?.addEventListener("click", () => toast("刪除保護", "模擬模式僅示範確認流程，不會實際刪除項目", "warning"));
    } else if (state.manageTab === "props") {
      const p = s.props;
      body.innerHTML = `
        <div class="sim-row-between">
          <div class="sim-row">
            <button type="button" class="sim-btn${!state.propsRaw ? " sim-btn-accent" : ""}" id="sp-visual">常用設定</button>
            <button type="button" class="sim-btn${state.propsRaw ? " sim-btn-accent" : ""}" id="sp-raw">進階設定 (${ADVANCED_PROPS.length})</button>
          </div>
          <div class="sim-row">
            <button type="button" class="sim-btn" id="sp-reload">重新載入</button>
            <button type="button" class="sim-btn sim-btn-accent" id="sp-save">驗證並儲存</button>
          </div>
        </div>
        ${!state.propsRaw ? `
          <div class="sim-grid-4">
            <div class="sim-field"><label class="sim-label">伺服器埠號 (server-port)</label><input class="sim-input" id="sp-port" value="${escapeHtml(p["server-port"])}"></div>
            <div class="sim-field"><label class="sim-label">人數上限 (max-players)</label><input class="sim-input" id="sp-max" value="${escapeHtml(p["max-players"])}"></div>
            <div class="sim-field"><label class="sim-label">預設遊戲模式 (gamemode)</label><select class="sim-select" id="sp-gm"><option value="0"${p.gamemode === "0" ? " selected" : ""}>生存 (survival)</option><option value="1"${p.gamemode === "1" ? " selected" : ""}>創造 (creative)</option><option value="2"${p.gamemode === "2" ? " selected" : ""}>冒險 (adventure)</option><option value="3"${p.gamemode === "3" ? " selected" : ""}>旁觀 (spectator)</option></select></div>
            <div class="sim-field"><label class="sim-label">遊戲難度 (difficulty)</label><select class="sim-select" id="sp-diff"><option value="0"${p.difficulty === "0" ? " selected" : ""}>和平 (peaceful)</option><option value="1"${p.difficulty === "1" ? " selected" : ""}>簡單 (easy)</option><option value="2"${p.difficulty === "2" ? " selected" : ""}>普通 (normal)</option><option value="3"${p.difficulty === "3" ? " selected" : ""}>困難 (hard)</option></select></div>
          </div>
          <div class="sim-field"><label class="sim-label">伺服器簡介 (motd)</label><input class="sim-input" id="sp-motd" value="${escapeHtml(p.motd)}"></div>
          <div class="sim-grid-4">
            <div class="sim-field"><label class="sim-label">視距 (view-distance)</label><input class="sim-input" value="${escapeHtml(p["view-distance"])}"></div>
            <div class="sim-field"><label class="sim-label">模擬距離 (simulation-distance)</label><input class="sim-input" value="${escapeHtml(p["simulation-distance"])}"></div>
            <div class="sim-field"><label class="sim-label">世界名稱 (level-name)</label><input class="sim-input" value="${escapeHtml(p["level-name"])}"></div>
            <div class="sim-field"><label class="sim-label">世界種子碼 (level-seed)</label><input class="sim-input" placeholder="留空隨機產生" value="${escapeHtml(p["level-seed"])}"></div>
          </div>
          <div class="sim-row">
            <label class="sim-switch"><input type="checkbox"${p["online-mode"] ? " checked" : ""}><span>正版驗證 (online-mode)</span></label>
            <label class="sim-switch"><input type="checkbox"${p["white-list"] ? " checked" : ""}><span>白名單 (white-list)</span></label>
            <label class="sim-switch"><input type="checkbox"${p.pvp ? " checked" : ""}><span>允許 PVP (pvp)</span></label>
          </div>
          <div class="sim-row">
            <label class="sim-switch"><input type="checkbox"${p["allow-flight"] ? " checked" : ""}><span>允許飛行 (allow-flight)</span></label>
            <label class="sim-switch"><input type="checkbox"${p["enable-command-block"] ? " checked" : ""}><span>指令方塊 (enable-command-block)</span></label>
            <label class="sim-switch"><input type="checkbox"${p.hardcore ? " checked" : ""}><span>極限模式 (hardcore)</span></label>
          </div>` : `
          <div class="sim-stack">${ADVANCED_PROPS.map((a) => `
            <div class="sim-item-row">
              <div class="sim-item-main"><div class="sim-item-title-row"><code class="sim-item-name">${a.key}</code><span class="sim-status-accent">${a.cat}</span></div><div class="sim-meta">${a.desc}</div></div>
              <input class="sim-input sim-w-160" value="${a.val}">
            </div>`).join("")}</div>`}`;
      body.querySelector("#sp-visual")?.addEventListener("click", () => { state.propsRaw = false; renderManageDetail(); });
      body.querySelector("#sp-raw")?.addEventListener("click", () => { state.propsRaw = true; renderManageDetail(); });
      body.querySelector("#sp-reload")?.addEventListener("click", () => toast("已重新載入", `${s.name}\\server.properties`, "info"));
      body.querySelector("#sp-save")?.addEventListener("click", () => toast("已驗證並儲存", "server.properties 內容驗證通過", "success"));
    } else if (state.manageTab === "backup") {
      body.innerHTML = `
        <div class="sim-row-between">
          <div class="sim-row">
            <button type="button" class="sim-btn sim-btn-accent" id="sb-create">立即建立備份</button>
            <button type="button" class="sim-btn sim-btn-danger" id="sb-restore"${state.selectedBackup ? "" : " disabled"}>還原選定備份</button>
            <button type="button" class="sim-btn sim-btn-danger" id="sb-delete"${state.selectedBackup ? "" : " disabled"}>刪除選定備份</button>
          </div>
          <div class="sim-row-nowrap">
            <span class="sim-label">排程備份：</span>
            <select class="sim-select sim-select-auto" id="sb-sched">
              ${["關閉", "每 1 小時", "每 3 小時", "每 6 小時", "每 12 小時", "每 24 小時"].map((t, i) => `<option value="${i}"${s.schedule === i ? " selected" : ""}>${t}</option>`).join("")}
            </select>
          </div>
        </div>
        <div class="sim-meta">${s.schedule > 0 ? `排程備份已啟用（${["", "每 1 小時", "每 3 小時", "每 6 小時", "每 12 小時", "每 24 小時"][s.schedule]}）` : "排程備份已關閉"}</div>
        <div class="sim-stack">
          ${s.backups.length === 0 ? `<div class="sim-meta">目前尚無備份壓縮檔。</div>` : s.backups.map((b) => `<div class="sim-item-row is-clickable${b === state.selectedBackup ? " is-selected" : ""}" data-bk="${escapeHtml(b)}"><span class="sim-mono">${escapeHtml(b)}</span></div>`).join("")}
        </div>`;
      body.querySelectorAll("[data-bk]").forEach((el) => el.addEventListener("click", () => { state.selectedBackup = el.dataset.bk; renderManageDetail(); }));
      body.querySelector("#sb-sched")?.addEventListener("change", (e) => { s.schedule = Number(e.target.value); renderManageDetail(); });
      body.querySelector("#sb-create")?.addEventListener("click", () => runBusy("建立備份快照中", () => {
        const name = `${s.name}_2026-12-21_1448.zip`;
        s.backups.unshift(name);
        state.selectedBackup = name;
        renderManageDetail();
        toast("備份完成", `已建立 ${name}`, "success");
      }));
      body.querySelector("#sb-restore")?.addEventListener("click", () => toast("備份還原完成", `已還原 ${state.selectedBackup}（已保留 logs/ 與 crash-reports/）`, "success"));
      body.querySelector("#sb-delete")?.addEventListener("click", () => {
        s.backups = s.backups.filter((x) => x !== state.selectedBackup);
        state.selectedBackup = s.backups[0] ?? "";
        renderManageDetail();
        toast("已刪除備份", "備份壓縮檔已移除", "info");
      });
    } else if (state.manageTab === "upgrade") {
      body.innerHTML = `
        <div class="sim-meta">升級前會強制建立備份並驗證目標 Minecraft 版本所需 Java，若失敗會自動回復至原設定與備份。</div>
        <div class="sim-grid-2">
          <div class="sim-field"><label class="sim-label">目標 Minecraft 版本</label><select class="sim-select" id="su-mc"><option value="1.21.4">1.21.4</option><option value="1.21.1">1.21.1</option></select></div>
          <div class="sim-field"><label class="sim-label">目標載入器版本</label><select class="sim-select"><option>（自動選擇最新）</option></select></div>
        </div>
        <div class="sim-row">
          <button type="button" class="sim-btn" id="su-load">載入版本清單</button>
          <button type="button" class="sim-btn sim-btn-accent" id="su-exec">執行安全升級</button>
        </div>`;
      body.querySelector("#su-load")?.addEventListener("click", () => toast("已載入版本", "已同步官方最新發行版本清單", "info"));
      body.querySelector("#su-exec")?.addEventListener("click", () => {
        const target = body.querySelector("#su-mc").value;
        runBusy(`安全升級至 ${s.loader} ${target}`, () => {
          s.mc = target;
          render();
          toast("核心升級完成", `${s.name} 已升級至 ${s.loader} ${target}`, "success");
        });
      });
    } else {
      const col = (title, listKey, addLabel, rmLabel) => `
        <div class="sim-field">
          <div class="sim-item-name">${title} (${s[listKey].length})</div>
          <div class="sim-row-nowrap"><input class="sim-input sim-grow" data-pl-in="${listKey}" placeholder="玩家名稱"><button type="button" class="sim-btn" data-pl-add="${listKey}">${addLabel}</button></div>
          <div class="sim-stack">${s[listKey].length === 0 ? `<div class="sim-meta">目前無紀錄。</div>` : s[listKey].map((n) => `<div class="sim-item-row"><span>${escapeHtml(n)}</span><button type="button" class="sim-btn" data-pl-rm="${listKey}" data-pl-name="${escapeHtml(n)}">${rmLabel}</button></div>`).join("")}</div>
        </div>`;
      body.innerHTML = `<div class="sim-grid-3">${col("管理員 ops.json", "ops", "新增", "移除")}${col("白名單 whitelist.json", "whitelist", "新增", "移除")}${col("封鎖名單 banned-players.json", "banned", "封鎖", "解封")}</div>`;
      body.querySelectorAll("[data-pl-add]").forEach((b) => b.addEventListener("click", () => {
        const k = b.dataset.plAdd;
        const val = body.querySelector(`[data-pl-in="${k}"]`).value.trim();
        if (!val) return;
        if (!s[k].includes(val)) s[k].push(val);
        renderManageDetail();
      }));
      body.querySelectorAll("[data-pl-rm]").forEach((b) => b.addEventListener("click", () => {
        const k = b.dataset.plRm;
        s[k] = s[k].filter((x) => x !== b.dataset.plName);
        renderManageDetail();
      }));
    }
  }

  function renderMonitor() {
    const s = cur();
    if (!s) return;
    document.getElementById("sim-mon-title").textContent = `伺服器監控：${s.name}`;
    const sub = document.getElementById("sim-mon-subtitle");
    sub.textContent = s.running ? "狀態：● 伺服器已就緒" : "狀態：○ 已停止（檢視最近日誌與崩潰報告）";
    sub.className = s.running ? "sim-status-on" : "sim-meta";

    document.getElementById("sim-mon-start").disabled = s.running;
    document.getElementById("sim-mon-stop").disabled = !s.running;
    document.getElementById("sim-mon-kill").disabled = !s.running;

    document.getElementById("sim-mon-mem").textContent = s.running ? "1,842 MB" : "0 MB";
    document.getElementById("sim-mon-cpu").textContent = s.running ? "14.2%" : "0.0%";
    document.getElementById("sim-mon-uptime").textContent = s.running ? "01:24:18" : "00:00:00";
    document.getElementById("sim-mon-online").textContent = String(s.running ? s.roster.filter((r) => r.online).length : 0);

    const ipBtn = document.getElementById("sim-mon-ip");
    ipBtn.textContent = state.ipVisible ? `203.0.113.42:${s.port}` : `•••.•••.•••.•••:${s.port}`;
    document.getElementById("sim-mon-toggle-ip").textContent = state.ipVisible ? "隱藏 IP" : "顯示 IP";

    document.getElementById("sim-mon-tab-players").textContent = `玩家列表與名單 (${s.roster.length})`;
    document.getElementById("sim-mon-tab-crashes").textContent = `崩潰報告 (${s.crashes.length})`;
    root.querySelectorAll("[data-sim-montab]").forEach((b) => b.classList.toggle("sim-btn-accent", b.dataset.simMontab === state.monTab));

    const body = document.getElementById("sim-mon-body");
    if (!body) return;
    if (state.monTab === "console") {
      const rows = s.logs.filter((r) => {
        if (state.consoleLevel !== "all" && r.sev !== state.consoleLevel) return false;
        if (state.consoleKeyword && !r.text.toLowerCase().includes(state.consoleKeyword.toLowerCase())) return false;
        return true;
      });
      body.innerHTML = `
        <div class="sim-card-head"><div class="sim-card-title">即時主控台</div><div class="sim-subtitle">自動捲動至最新輸出；指令欄支援鍵盤 ↑／↓ 切換歷史指令，Ctrl+＋／－ 可調整字型大小。</div></div>
        <div class="sim-row">
          <select class="sim-select sim-select-auto" id="mc-lvl"><option value="all">全部</option><option value="info"${state.consoleLevel === "info" ? " selected" : ""}>資訊</option><option value="warn"${state.consoleLevel === "warn" ? " selected" : ""}>警告</option><option value="error"${state.consoleLevel === "error" ? " selected" : ""}>錯誤</option></select>
          <input class="sim-input sim-grow" id="mc-kw" placeholder="關鍵字篩選（不分大小寫）..." value="${escapeHtml(state.consoleKeyword)}">
          <label class="sim-switch"><input type="checkbox" checked><span>自動捲動</span></label>
          <button type="button" class="sim-btn" id="mc-fminus">A-</button>
          <button type="button" class="sim-btn" id="mc-fplus">A+</button>
          <button type="button" class="sim-btn" id="mc-clear">清除畫面</button>
        </div>
        <div class="sim-console" id="mc-console">
          ${rows.length === 0 ? `<div class="sim-log-info">尚無主控台輸出。</div>` : rows.map((r) => `<div class="sim-console-row"><span class="sim-log-tag sim-log-${r.sev}">[${r.tag}]</span><span>${escapeHtml(r.text)}</span></div>`).join("")}
        </div>
        <div class="sim-row-nowrap">
          <input class="sim-input sim-grow" id="mc-cmd" placeholder="${s.running ? "輸入伺服器指令（按 Enter 送出）..." : "伺服器已停止，請先啟動伺服器後再輸入指令"}"${s.running ? "" : " disabled"}>
          <button type="button" class="sim-btn sim-btn-accent" id="mc-send"${s.running ? "" : " disabled"}>送出指令</button>
        </div>`;
      body.querySelector("#mc-lvl")?.addEventListener("change", (e) => { state.consoleLevel = e.target.value; renderMonitor(); });
      const consoleEl = body.querySelector("#mc-console");
      if (consoleEl) consoleEl.style.fontSize = `${state.consoleFont}px`;
      body.querySelector("#mc-kw")?.addEventListener("input", (e) => { state.consoleKeyword = e.target.value; renderMonitor(); });
      body.querySelector("#mc-fminus")?.addEventListener("click", () => { state.consoleFont = Math.max(10, state.consoleFont - 1); renderMonitor(); });
      body.querySelector("#mc-fplus")?.addEventListener("click", () => { state.consoleFont = Math.min(20, state.consoleFont + 1); renderMonitor(); });
      body.querySelector("#mc-clear")?.addEventListener("click", () => { s.logs = []; renderMonitor(); });
      const send = () => {
        const val = body.querySelector("#mc-cmd")?.value.trim();
        if (!val) return;
        s.logs.push({ tag: "INFO", sev: "info", text: `> ${val}` }, { tag: "SYS", sev: "sys", text: `已送出指令：${val}` });
        renderMonitor();
      };
      body.querySelector("#mc-send")?.addEventListener("click", send);
      body.querySelector("#mc-cmd")?.addEventListener("keydown", (e) => { if (e.key === "Enter") send(); });
    } else if (state.monTab === "players") {
      body.innerHTML = `
        <div class="sim-card-head"><div class="sim-card-title">玩家列表（線上 ${s.running ? s.roster.filter((r) => r.online).length : 0} ／ 共 ${s.roster.length}）</div><div class="sim-subtitle">點擊玩家名稱即可複製；右側按鈕可直接執行管理指令（OP、踢出、封鎖、封鎖 IP）。</div></div>
        <div class="sim-stack">
          ${s.roster.map((r) => `
            <div class="sim-item-row">
              <div class="sim-row"><span class="${s.running && r.online ? "sim-status-on" : "sim-status-off"}">${s.running && r.online ? "● 線上" : "○ 離線"}</span><strong class="sim-item-name">${escapeHtml(r.name)}</strong>${r.op ? `<span class="sim-status-accent">[OP]</span>` : ""}</div>
              <div class="sim-row-nowrap">
                <button type="button" class="sim-btn"${s.running ? "" : " disabled"} data-mp-cmd="${r.op ? "deop" : "op"} ${escapeHtml(r.name)}">${r.op ? "取消 OP" : "OP"}</button>
                <button type="button" class="sim-btn"${s.running && r.online ? "" : " disabled"} data-mp-cmd="kick ${escapeHtml(r.name)}">踢出</button>
                <button type="button" class="sim-btn"${s.running ? "" : " disabled"} data-mp-cmd="ban ${escapeHtml(r.name)}">封鎖</button>
                <button type="button" class="sim-btn"${s.running ? "" : " disabled"} data-mp-cmd="ban-ip ${escapeHtml(r.name)}">封鎖 IP</button>
              </div>
            </div>`).join("")}
        </div>
        <div class="sim-grid-2">
          <div class="sim-card"><div class="sim-card-title">管理員 (${s.ops.length})</div><div class="sim-meta">${escapeHtml(s.ops.join("、") || "無紀錄")}</div></div>
          <div class="sim-card"><div class="sim-card-title">白名單 (${s.whitelist.length})</div><div class="sim-meta">${escapeHtml(s.whitelist.join("、") || "無紀錄")}</div></div>
          <div class="sim-card"><div class="sim-card-title">封鎖玩家 (${s.banned.length})</div><div class="sim-meta">${escapeHtml(s.banned.join("、") || "無紀錄")}</div></div>
          <div class="sim-card"><div class="sim-card-title">封鎖 IP (${s.bannedIps.length})</div><div class="sim-meta">${escapeHtml(s.bannedIps.join("、") || "無紀錄")}</div></div>
        </div>`;
      body.querySelectorAll("[data-mp-cmd]").forEach((b) => b.addEventListener("click", () => toast("已送出指令", b.dataset.mpCmd, "info")));
    } else {
      body.innerHTML = `
        <div class="sim-card-head"><div class="sim-card-title">崩潰報告 (crash-reports/)</div><div class="sim-subtitle">${s.crashes.length === 0 ? "目前尚無崩潰報告。" : "點擊任一報告檔名檢視內容（上限 2 MB）。"}</div></div>
        <div class="sim-stack">${s.crashes.map((c) => `<div class="sim-item-row is-clickable${state.selectedCrash === c.file ? " is-selected" : ""}" data-cr="${escapeHtml(c.file)}"><span class="sim-mono">${escapeHtml(c.file)}</span><span class="sim-meta">${escapeHtml(c.size)}</span></div>`).join("")}</div>
        ${state.selectedCrash ? (() => {
          const found = s.crashes.find((x) => x.file === state.selectedCrash);
          return found ? `<div class="sim-row"><button type="button" class="sim-btn sim-btn-danger" id="cr-del">刪除選定報告</button></div><pre class="sim-crash-view">${escapeHtml(found.content)}</pre>` : "";
        })() : ""}`;
      body.querySelectorAll("[data-cr]").forEach((el) => el.addEventListener("click", () => { state.selectedCrash = el.dataset.cr; renderMonitor(); }));
      body.querySelector("#cr-del")?.addEventListener("click", () => {
        s.crashes = s.crashes.filter((x) => x.file !== state.selectedCrash);
        state.selectedCrash = "";
        renderMonitor();
        toast("已刪除報告", "崩潰報告已移除", "info");
      });
    }
  }

  function renderMods() {
    const s = cur();
    if (!s) return;
    const sel = document.getElementById("sim-mods-server");
    sel.innerHTML = state.servers.map((x) => `<option value="${escapeHtml(x.name)}"${x.name === s.name ? " selected" : ""}>${escapeHtml(x.name)}</option>`).join("");
    document.getElementById("sim-mods-target-title").textContent = `目前目標：${s.name}`;
    document.getElementById("sim-mods-dir").textContent = `內容目錄：${state.rootDir}\\servers\\${s.name}\\${s.loader === "Paper" ? "plugins" : "mods"}`;
    document.getElementById("sim-mods-tab-local").textContent = `已安裝清單 (${s.mods.length})`;
    document.getElementById("sim-mods-tab-queue").textContent = `安裝佇列 (${state.queue.length})`;
    root.querySelectorAll("[data-sim-modtab]").forEach((b) => b.classList.toggle("sim-btn-accent", b.dataset.simModtab === state.modsTab));

    const body = document.getElementById("sim-mods-body");
    if (!body) return;
    if (state.modsTab === "local") {
      const list = s.mods.filter((m) => {
        if (state.modsStatus === "on" && !m.enabled) return false;
        if (state.modsStatus === "off" && m.enabled) return false;
        if (state.modsFilter && !`${m.name} ${m.id} ${m.file}`.toLowerCase().includes(state.modsFilter.toLowerCase())) return false;
        return true;
      });
      body.innerHTML = `
        <div class="sim-card-title">已安裝項目</div>
        <div class="sim-row">
          <input class="sim-input sim-grow" id="mm-search" placeholder="搜尋名稱、ID 或檔名..." value="${escapeHtml(state.modsFilter)}">
          <select class="sim-select sim-select-auto" id="mm-status"><option value="all">全部</option><option value="on"${state.modsStatus === "on" ? " selected" : ""}>已啟用</option><option value="off"${state.modsStatus === "off" ? " selected" : ""}>已停用</option></select>
          <button type="button" class="sim-btn" id="mm-sel-all">全選</button>
          <button type="button" class="sim-btn" id="mm-exp-txt">匯出 TXT</button>
          <button type="button" class="sim-btn" id="mm-exp-json">匯出 JSON</button>
          <button type="button" class="sim-btn" id="mm-exp-html">匯出 HTML</button>
          <button type="button" class="sim-btn" id="mm-exp-xlsx">匯出 XLSX</button>
        </div>
        <div class="sim-stack">${list.map((m, i) => `
          <div class="sim-item-row">
            <input type="checkbox"${m.selected ? " checked" : ""} data-mm-chk="${i}" aria-label="選取 ${escapeHtml(m.name)}">
            <div class="sim-item-main">
              <div class="sim-item-title-row"><span class="sim-item-name">${escapeHtml(m.name)}</span><span class="${m.enabled ? "sim-status-on" : "sim-status-warn"}">${m.enabled ? "已啟用" : "已停用"}</span></div>
              <div class="sim-meta">${escapeHtml(m.id)}  ｜  v${escapeHtml(m.ver)}  ｜  ${escapeHtml(m.loader)}  ｜  ${escapeHtml(m.size)}  ｜  by ${escapeHtml(m.author)}</div>
              <div class="sim-mono">${escapeHtml(m.file)}</div>
            </div>
            <div class="sim-row-nowrap">
              <button type="button" class="sim-btn" data-mm-toggle="${escapeHtml(m.file)}">${m.enabled ? "停用" : "啟用"}</button>
              <button type="button" class="sim-btn sim-btn-danger" data-mm-del="${escapeHtml(m.file)}">刪除</button>
            </div>
          </div>`).join("")}</div>`;
      body.querySelector("#mm-search")?.addEventListener("input", (e) => { state.modsFilter = e.target.value; renderMods(); });
      body.querySelector("#mm-status")?.addEventListener("change", (e) => { state.modsStatus = e.target.value; renderMods(); });
      body.querySelector("#mm-sel-all")?.addEventListener("click", () => { s.mods.forEach((m) => (m.selected = true)); renderMods(); });
      ["txt", "json", "html", "xlsx"].forEach((fmt) =>
        body.querySelector(`#mm-exp-${fmt}`)?.addEventListener("click", () => toast("匯出成功", `已匯出 ${s.name}_mods.${fmt}`, "success"))
      );
      body.querySelectorAll("[data-mm-toggle]").forEach((b) => b.addEventListener("click", () => {
        const it = s.mods.find((m) => m.file === b.dataset.mmToggle);
        if (it) { it.enabled = !it.enabled; renderMods(); }
      }));
      body.querySelectorAll("[data-mm-del]").forEach((b) => b.addEventListener("click", () => {
        s.mods = s.mods.filter((m) => m.file !== b.dataset.mmDel);
        renderMods();
        toast("已刪除項目", b.dataset.mmDel, "info");
      }));
    } else if (state.modsTab === "queue") {
      body.innerHTML = `
        <div class="sim-card-head"><div class="sim-card-title">安裝佇列</div><div class="sim-subtitle">將本機 .jar 加入佇列後批次安裝至目前伺服器的 mods/ 或 plugins/ 目錄。</div></div>
        <div class="sim-row-nowrap"><input class="sim-input sim-grow" placeholder="輸入或選擇本機 .jar 檔案完整路徑..."><button type="button" class="sim-btn" id="mq-browse">瀏覽...</button><button type="button" class="sim-btn" id="mq-add">加入佇列</button></div>
        <div class="sim-row"><button type="button" class="sim-btn sim-btn-accent" id="mq-run"${state.queue.length ? "" : " disabled"}>執行安裝</button><button type="button" class="sim-btn" id="mq-clear"${state.queue.length ? "" : " disabled"}>清除已完成</button></div>
        ${state.queue.length === 0 ? `<div class="sim-meta">目前佇列為空。</div>` : `<div class="sim-stack">${state.queue.map((q) => `<div class="sim-item-row"><div><strong class="sim-item-name">${escapeHtml(q.name)}</strong> <span class="sim-status-accent">待安裝</span><div class="sim-meta">${escapeHtml(q.version)} · Modrinth</div></div></div>`).join("")}</div>`}`;
      body.querySelector("#mq-browse")?.addEventListener("click", () => toast("模擬瀏覽", "實機將開啟 Windows 檔案選取器（.jar）", "info"));
      body.querySelector("#mq-run")?.addEventListener("click", () => runBusy("下載並驗證 SHA-512 雜湊中", () => {
        state.queue.forEach((q) => s.mods.push({ file: `${q.id}-${q.version}.jar`, name: q.name, id: q.id, ver: q.version, loader: s.loader, size: "0.9 MB", author: q.author, enabled: true, selected: false }));
        state.queue = [];
        renderMods();
        toast("安裝完成", "已將佇列項目安裝至伺服器目錄", "success");
      }));
      body.querySelector("#mq-clear")?.addEventListener("click", () => { state.queue = []; renderMods(); });
    } else {
      const hits = MODRINTH_ITEMS.filter((it) => it.loaders.includes(s.loader) && (!state.modrinthQuery || it.name.toLowerCase().includes(state.modrinthQuery.toLowerCase())));
      body.innerHTML = `
        <div class="sim-card-head"><div class="sim-card-title">網路瀏覽與安裝（Modrinth）</div><div class="sim-subtitle">依目前目標伺服器的載入器與 Minecraft 版本搜尋並安全下載驗證 SHA-512。</div></div>
        <div class="sim-row">
          <input class="sim-input sim-grow" id="mr-q" placeholder="輸入關鍵字搜尋模組／外掛（例如：Sodium、Lithium、EssentialsX）..." value="${escapeHtml(state.modrinthQuery)}">
          <select class="sim-select sim-select-auto"><option>相關度</option><option>下載數</option><option>更新時間</option><option>最新發布</option></select>
          <button type="button" class="sim-btn sim-btn-accent" id="mr-go">搜尋</button>
        </div>
        <div class="sim-stack">${hits.map((h) => `
          <div class="sim-item-row">
            <div class="sim-item-main">
              <div class="sim-item-title-row"><span class="sim-item-name">${escapeHtml(h.name)}</span><span class="sim-meta">by ${escapeHtml(h.author)}</span><span class="sim-status-accent">下載：${escapeHtml(h.downloads)}</span></div>
              <div class="sim-meta">${escapeHtml(h.desc)}</div>
            </div>
            <div class="sim-row-nowrap">
              <button type="button" class="sim-btn" data-mr-ver="${escapeHtml(h.id)}">版本與相依</button>
              <button type="button" class="sim-btn sim-btn-accent" data-mr-inst="${escapeHtml(h.id)}">安裝最新版</button>
            </div>
          </div>`).join("")}</div>`;
      body.querySelector("#mr-go")?.addEventListener("click", () => { state.modrinthQuery = body.querySelector("#mr-q").value.trim(); renderMods(); });
      body.querySelectorAll("[data-mr-ver]").forEach((b) => b.addEventListener("click", () => toast("相容版本檢查", "已驗證與目前核心無相依衝突", "info")));
      body.querySelectorAll("[data-mr-inst]").forEach((b) => b.addEventListener("click", () => {
        const item = MODRINTH_ITEMS.find((x) => x.id === b.dataset.mrInst);
        if (item && !state.queue.some((q) => q.id === item.id)) {
          state.queue.push(item);
          renderMods();
          toast("已加入安裝佇列", `${item.name} (${item.version})`, "success");
        }
      }));
    }
  }

  function renderJava() {
    const box = document.getElementById("sim-java-list");
    document.getElementById("sim-java-heading").textContent = `已偵測的 Java 環境（${state.javaItems.length}）`;
    box.innerHTML = state.javaItems.map((j) => `
      <div class="sim-item-row">
        <div class="sim-item-main">
          <div class="sim-item-title-row"><span class="sim-item-name">${escapeHtml(j.major)}</span><span class="sim-status-accent">${escapeHtml(j.arch)}</span><span class="sim-meta">${escapeHtml(j.vendor)}</span></div>
          <div class="sim-meta">${escapeHtml(j.ver)}</div>
          <div class="sim-mono">${escapeHtml(j.path)}</div>
        </div>
      </div>`).join("");
  }

  function renderSwatches() {
    const box = document.getElementById("sim-swatch-row");
    if (!box) return;
    box.innerHTML = ACCENT_SWATCHES.map((sw) =>
      `<button type="button" class="sim-swatch${state.accent.toUpperCase() === sw.hex ? " is-active" : ""}" data-accent="${sw.hex}" aria-label="${sw.label}" title="${sw.label}"></button>`
    ).join("");
    box.querySelectorAll("[data-accent]").forEach((b) => b.addEventListener("click", () => applyAccent(b.dataset.accent)));
  }

  function applyAccent(hex) {
    if (!/^#[0-9a-fA-F]{6}$/.test(hex)) {
      toast("色碼格式無效", "請輸入 #RRGGBB 格式", "error");
      return;
    }
    state.accent = hex.toUpperCase();
    root.style.setProperty("--sim-accent", state.accent);
    document.getElementById("sim-set-accent-hex").value = state.accent;
    document.getElementById("sim-accent-subtitle").textContent = `目前強調色：${state.accent}（套用至導覽選取條、強調按鈕與焦點框）`;
    renderSwatches();
    toast("已套用強調色", state.accent, "success");
  }

  function render() {
    renderStats();
    renderServerList();
    renderManageDetail();
    renderMonitor();
    renderMods();
    renderJava();
    renderSwatches();
  }

  // 全域導覽與側邊欄收合
  root.querySelectorAll("[data-sim-nav]").forEach((b) => b.addEventListener("click", () => setPage(b.dataset.simNav)));
  document.getElementById("sim-sidebar-toggle")?.addEventListener("click", () => {
    const sb = document.getElementById("sim-sidebar");
    const compact = sb.classList.toggle("is-compact");
    const btn = document.getElementById("sim-sidebar-toggle");
    btn.setAttribute("aria-label", compact ? "展開導覽列" : "收合導覽列");
    btn.title = compact ? "展開導覽列" : "收合導覽列";
  });
  document.querySelectorAll("[data-sim-jump]").forEach((b) => b.addEventListener("click", () => {
    const t = b.dataset.simJump;
    if (t === "manage-players") { state.manageTab = "players"; setPage("manage"); }
    else if (t === "manage-props") { state.manageTab = "props"; setPage("manage"); }
    else setPage(t);
  }));
  document.getElementById("sim-open-root-btn")?.addEventListener("click", () => toast("開啟資料夾", state.rootDir, "info"));

  // 建立伺服器頁
  const syncCreateJvm = () => {
    const mc = document.getElementById("sim-create-mc").value;
    document.getElementById("sim-create-jvm-preview").textContent = jvmPreview(mc);
  };
  document.getElementById("sim-create-mc")?.addEventListener("change", syncCreateJvm);
  document.getElementById("sim-create-loader")?.addEventListener("change", (e) => {
    const isForge = e.target.value === "Forge" || e.target.value === "NeoForge";
    const verSel = document.getElementById("sim-create-loader-ver");
    if (verSel) verSel.disabled = !isForge;
  });
  document.getElementById("sim-create-submit")?.addEventListener("click", () => {
    if (!document.getElementById("sim-create-eula").checked) {
      toast("尚未同意條款", "請先開啟同意 Minecraft EULA", "error");
      return;
    }
    const name = document.getElementById("sim-create-name").value.trim() || "NewServer";
    const loader = document.getElementById("sim-create-loader").value;
    const mc = document.getElementById("sim-create-mc").value;
    const ramMax = Number(document.getElementById("sim-create-ram-max").value) || 4096;
    runBusy(`建立伺服器 ${name}`, () => {
      state.servers.push({
        name, loader, mc, ramMax, ramMin: 1024, running: false,
        java: `Java ${JAVA_MAP[mc] ?? 21} 已就緒`, javaReady: true, javaPath: "", backupPath: "", jvmArgs: "", useRecJvm: true,
        size: "48 MB", port: 25565 + state.servers.length, schedule: 0,
        props: { "server-port": String(25565 + state.servers.length), "max-players": "20", gamemode: "0", difficulty: "1", motd: name, "view-distance": "10", "simulation-distance": "10", "level-name": "world", "level-seed": "", "online-mode": true, "white-list": false, pvp: true, "allow-flight": false, "enable-command-block": false, hardcore: false },
        backups: [], ops: [], whitelist: [], banned: [], bannedIps: [], roster: [], crashes: [],
        logs: [{ tag: "SYS", sev: "sys", text: "尚未啟動" }], mods: [],
      });
      state.selected = name;
      setPage("manage");
      toast("建立完成", `已建立「${name}」並寫入 servers.json`, "success");
    });
  });
  document.getElementById("sim-create-back")?.addEventListener("click", () => setPage("manage"));
  document.getElementById("sim-create-open-root")?.addEventListener("click", () => toast("開啟根目錄", state.rootDir, "info"));
  document.getElementById("sim-create-reset")?.addEventListener("click", () => {
    document.getElementById("sim-create-name").value = "";
    toast("已重設表單", "已恢復預設建立參數", "info");
  });

  // 管理頁快速操作與子頁籤
  document.getElementById("sim-mq-create")?.addEventListener("click", () => setPage("create"));
  document.getElementById("sim-mq-import")?.addEventListener("click", () => setPage("import"));
  document.getElementById("sim-mq-root")?.addEventListener("click", () => toast("開啟根目錄", state.rootDir, "info"));
  document.getElementById("sim-mq-scan")?.addEventListener("click", () => toast("重新偵測完成", `已掃描 ${state.servers.length} 台伺服器`, "info"));
  document.getElementById("sim-mq-refresh")?.addEventListener("click", () => { render(); toast("已重新整理", "已更新伺服器狀態", "info"); });
  document.getElementById("sim-mq-relocate")?.addEventListener("click", () => {
    const val = document.getElementById("sim-new-root").value.trim();
    if (!val) { toast("請輸入路徑", "請先輸入新的伺服器根目錄", "warning"); return; }
    state.rootDir = val;
    renderStats();
    toast("模擬遷移完成", `伺服器根目錄已切換至 ${val}`, "success");
  });
  root.querySelectorAll("[data-sim-mtab]").forEach((b) => b.addEventListener("click", () => { state.manageTab = b.dataset.simMtab; renderManageDetail(); }));

  // 監控頁控制
  document.getElementById("sim-mon-start")?.addEventListener("click", () => { const s = cur(); s.running = true; s.logs.push({ tag: "INFO", sev: "info", text: "Done (3.812s)! For help, type \"help\"" }); render(); toast("伺服器已啟動", s.name, "success"); });
  document.getElementById("sim-mon-stop")?.addEventListener("click", () => { const s = cur(); s.running = false; s.logs.push({ tag: "SYS", sev: "sys", text: "已安全停止伺服器" }); render(); toast("已停止伺服器", s.name, "info"); });
  document.getElementById("sim-mon-kill")?.addEventListener("click", () => { const s = cur(); s.running = false; s.logs.push({ tag: "WARN", sev: "warn", text: "已強制終止伺服器行程" }); render(); toast("已強制終止", s.name, "warning"); });
  document.getElementById("sim-mon-refresh")?.addEventListener("click", () => renderMonitor());
  document.getElementById("sim-mon-back")?.addEventListener("click", () => setPage("manage"));
  document.getElementById("sim-mon-toggle-ip")?.addEventListener("click", () => { state.ipVisible = !state.ipVisible; renderMonitor(); });
  document.getElementById("sim-mon-copy-ip")?.addEventListener("click", () => toast("已複製連線位址", `203.0.113.42:${cur().port}`, "success"));
  document.getElementById("sim-mon-ip")?.addEventListener("click", () => toast("已複製連線位址", `203.0.113.42:${cur().port}`, "success"));
  document.getElementById("sim-mon-reprobe")?.addEventListener("click", () => toast("重新探測完成", "通訊埠 25565 連線正常", "success"));
  root.querySelectorAll("[data-sim-montab]").forEach((b) => b.addEventListener("click", () => { state.monTab = b.dataset.simMontab; renderMonitor(); }));

  // 模組頁控制
  document.getElementById("sim-mods-server")?.addEventListener("change", (e) => { state.selected = e.target.value; render(); });
  document.getElementById("sim-mods-rescan")?.addEventListener("click", () => toast("重新掃描完成", `已更新 ${cur().name} 項目清單`, "info"));
  document.getElementById("sim-mods-opendir")?.addEventListener("click", () => toast("開啟內容目錄", `${state.rootDir}\\servers\\${cur().name}\\${cur().loader === "Paper" ? "plugins" : "mods"}`, "info"));
  document.getElementById("sim-mods-enable-all")?.addEventListener("click", () => { cur().mods.forEach((m) => (m.enabled = true)); renderMods(); });
  document.getElementById("sim-mods-disable-all")?.addEventListener("click", () => { cur().mods.forEach((m) => (m.enabled = false)); renderMods(); });
  root.querySelectorAll("[data-sim-modtab]").forEach((b) => b.addEventListener("click", () => { state.modsTab = b.dataset.simModtab; renderMods(); }));

  // Java 頁
  document.getElementById("sim-java-scan")?.addEventListener("click", () => toast("掃描完成", `偵測到 ${state.javaItems.length} 個可用 Java 環境`, "info"));
  document.getElementById("sim-java-check")?.addEventListener("click", () => toast("檢查完成", "已安裝的 Java 皆為最新版本", "success"));
  document.getElementById("sim-java-install")?.addEventListener("click", () => {
    const ver = document.getElementById("sim-java-ver").value;
    runBusy(`winget 安裝 ${ver}`, () => toast("安裝完成", `${ver} 已就緒`, "success"));
  });

  // 匯入頁
  root.querySelectorAll("[data-imp-kind]").forEach((b) => b.addEventListener("click", () => {
    state.importKind = b.dataset.impKind;
    root.querySelectorAll("[data-imp-kind]").forEach((x) => x.classList.toggle("sim-btn-accent", x.dataset.impKind === state.importKind));
    document.getElementById("sim-imp-non-mrpack").hidden = state.importKind === "mrpack";
    document.getElementById("sim-imp-mrpack-hint").hidden = state.importKind !== "mrpack";
  }));
  root.querySelectorAll("[data-imp-mode]").forEach((b) => b.addEventListener("click", () => {
    state.importMode = b.dataset.impMode;
    root.querySelectorAll("[data-imp-mode]").forEach((x) => x.classList.toggle("sim-btn-accent", x.dataset.impMode === state.importMode));
  }));
  document.getElementById("sim-imp-submit")?.addEventListener("click", () => {
    const name = document.getElementById("sim-imp-name").value.trim() || "Imported-Pack";
    runBusy("匯入伺服器中", () => toast("匯入成功", `已模擬匯入「${name}」`, "success"));
  });
  document.getElementById("sim-imp-back")?.addEventListener("click", () => setPage("manage"));

  // 設定頁
  document.getElementById("sim-set-theme")?.addEventListener("change", (e) => {
    root.dataset.simTheme = e.target.value;
    toast("主題已更新", e.target.selectedOptions[0].textContent, "info");
  });
  document.getElementById("sim-set-scale")?.addEventListener("change", (e) => {
    toast("已儲存縮放倍率", `已設為「${e.target.selectedOptions[0].textContent}」，實機重新啟動後生效`, "info");
  });
  document.getElementById("sim-set-apply-accent")?.addEventListener("click", () => applyAccent(document.getElementById("sim-set-accent-hex").value.trim()));
  document.getElementById("sim-set-reset-accent")?.addEventListener("click", () => applyAccent("#0078D4"));
  document.getElementById("sim-set-test-sound")?.addEventListener("click", () => toast("提示音效", "實機將播放 Windows 系統提示音", "info"));
  document.getElementById("sim-set-check-update")?.addEventListener("click", () => toast("檢查更新完成", "目前已是最新版本（v3.0.0）", "success"));
  document.getElementById("sim-set-ret-apply")?.addEventListener("click", () => toast("已套用", `備份保留份數已更新為 ${document.getElementById("sim-set-ret").value} 份`, "success"));

  render();
}

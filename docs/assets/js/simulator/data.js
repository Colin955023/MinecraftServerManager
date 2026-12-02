// 示意資料：MC_JAVA_MAP 等對映為寫死值，僅供展示；實際 App 依 Mojang 官方資料取得。
export const MC_JAVA_MAP = {
  "26.1": 25,
  "1.21.10": 21,
  "1.21.4": 21,
  "1.21.1": 21,
  "1.20.4": 17,
  "1.19.4": 17
};

export const LOADER_VERSIONS = {
  Paper: ["最新穩定版 (Paper)"],
  Fabric: ["0.16.10", "0.16.9"],
  Quilt: ["0.27.1", "0.26.4"],
  Forge: ["54.1.0", "54.0.26", "49.1.13", "45.3.0"],
  NeoForge: ["21.4.112-beta", "21.1.121", "20.4.237"]
};

/** 升級核心對話框可選的 Minecraft 版本（新到舊，依目前版本過濾） */
export const UPGRADE_MC_VERSIONS = ["26.1", "1.21.10", "1.21.4", "1.21.1", "1.20.4", "1.19.4"];

/** 升級核心對話框可選的載入器版本（新到舊；Vanilla 不顯示） */
export const UPGRADE_LOADER_VERSIONS = {
  Paper: ["232", "220", "212"],
  Fabric: ["0.17.2", "0.16.10", "0.16.9"],
  Quilt: ["0.28.0", "0.27.1", "0.26.4"],
  Forge: ["54.1.0", "54.0.26", "49.1.13"],
  NeoForge: ["21.4.112-beta", "21.1.172", "21.1.121"]
};

/** 示範用 Modrinth 模組包（.mrpack）內容 */
export const MRPACK_DEMO = {
  path: "D:\\Downloads\\Cozy-Fabric-Pack-1.2.0.mrpack",
  name: "Cozy Fabric Pack",
  mc: "1.21.1",
  loader: "Fabric",
  loaderVersion: "0.16.10",
  files: [
    { path: "mods/fabric-api-0.115.1+1.21.1.jar", modId: "fabric-api", optional: false, size: "2.3 MB" },
    { path: "mods/lithium-fabric-mc1.21.1-0.13.1.jar", modId: "lithium", optional: false, size: "684 KB" },
    { path: "mods/ferritecore-7.0.2-fabric.jar", modId: "ferrite-core", optional: false, size: "112 KB" },
    { path: "mods/cloth-config-15.0.140-fabric.jar", modId: "cloth-config", optional: false, size: "1.2 MB" },
    { path: "mods/sodium-fabric-0.6.5+mc1.21.1.jar", modId: "sodium", optional: true, size: "1.0 MB" },
    { path: "mods/spark-1.10.109-fabric.jar", modId: "spark", optional: true, size: "1.4 MB" },
    { path: "config/cozy-motd.json", modId: null, optional: true, size: "2 KB" }
  ]
};

export const DANGEROUS_JVM_PREFIXES = [
  "@",
  "-XX:OnError",
  "-XX:OnOutOfMemoryError",
  "-XX:VMOptionsFile",
  "-XX:OptionsFile",
  "-XX:Flags",
  "-javaagent:",
  "-agentpath",
  "-agentlib",
  "-Xrun",
  "-Xbootclasspath",
  "-XX:ErrorFile=",
  "-Djava.system.class.loader="
];

export const JVM_PRESETS_ZGC = [
  { opt: "-XX:+UseZGC", desc: "啟用低延遲 ZGC 垃圾回收器（Java 21+ 建議；Java 23+ 預設為世代化 ZGC）" },
  { opt: "-XX:+ZGenerational", desc: "啟用世代化 ZGC 以降低停頓時間（Java 21–22 適用；Java 23+ 預設啟用）" },
  { opt: "-XX:+AlwaysPreTouch", desc: "啟動時預先配置記憶體分頁，減少執行期抖動" },
  { opt: "-XX:+DisableExplicitGC", desc: "忽略外掛或模組呼叫 System.gc()，避免非預期停頓" }
];

export const JVM_PRESETS_G1 = [
  { opt: "-XX:+UseG1GC", desc: "啟用 G1GC 收集器（Java 8～17 建議）" },
  { opt: "-XX:+ParallelRefProcEnabled", desc: "並行處理物件參考，縮短停頓時間" },
  { opt: "-XX:MaxGCPauseMillis=200", desc: "設定單次 GC 最大停頓目標（200 ms）" },
  { opt: "-XX:+UnlockExperimentalVMOptions", desc: "解鎖實驗性 G1GC 調整參數（Aikar's Flags）" },
  { opt: "-XX:+DisableExplicitGC", desc: "忽略外掛或模組呼叫 System.gc()，避免非預期停頓" },
  { opt: "-XX:+AlwaysPreTouch", desc: "啟動時預先分派堆積記憶體分頁" },
  { opt: "-XX:G1NewSizePercent=30", desc: "設定新生代最小比例為 30%" },
  { opt: "-XX:G1MaxNewSizePercent=40", desc: "設定新生代最大比例為 40%" },
  { opt: "-XX:G1HeapRegionSize=8M", desc: "設定 G1 區域大小為 8 MB" },
  { opt: "-XX:G1ReservePercent=20", desc: "保留 20% 空間作為疏散緩衝" },
  { opt: "-XX:InitiatingHeapOccupancyPercent=15", desc: "堆積佔用達 15% 時觸發並行標記週期" }
];

export const MODRINTH_CATALOG = [
  {
    id: "fabric-api",
    published: "2018-12-01",
    updated: "2026-11-10",
    name: "Fabric API",
    author: "modmuss50",
    downloads: 95400000,
    dlText: "95.4M",
    latest: "0.115.1+1.21.1",
    loaders: ["Fabric", "Quilt"],
    mc: "1.21.1",
    desc: "大多數 Fabric 模組運作所需的官方核心 API 函式庫",
    deps: []
  },
  {
    id: "sodium",
    published: "2020-01-04",
    updated: "2026-10-28",
    name: "Sodium",
    author: "jellysquid3",
    downloads: 48200000,
    dlText: "48.2M",
    latest: "mc1.21.1-0.6.5",
    loaders: ["Fabric", "Quilt", "NeoForge"],
    mc: "1.21.1",
    desc: "現代化引擎效能最佳化與幀率提升模組",
    deps: ["fabric-api"]
  },
  {
    id: "lithium",
    published: "2019-11-20",
    updated: "2026-11-03",
    name: "Lithium",
    author: "jellysquid3",
    downloads: 31700000,
    dlText: "31.7M",
    latest: "mc1.21.1-0.13.1",
    loaders: ["Fabric", "Quilt", "NeoForge"],
    mc: "1.21.1",
    desc: "不影響原版遊戲邏輯的伺服器物理與 AI 效能最佳化",
    deps: []
  },
  {
    id: "cloth-config",
    published: "2019-06-15",
    updated: "2026-09-30",
    name: "Cloth Config API",
    author: "shedaniel",
    downloads: 42500000,
    dlText: "42.5M",
    latest: "15.0.140+fabric",
    loaders: ["Fabric", "Quilt", "Forge", "NeoForge"],
    mc: "1.21.1",
    desc: "眾多模組共用的設定介面相依函式庫",
    deps: []
  },
  {
    id: "ferrite-core",
    published: "2020-11-08",
    updated: "2026-08-22",
    name: "FerriteCore",
    author: "malte0811",
    downloads: 38900000,
    dlText: "38.9M",
    latest: "7.0.2",
    loaders: ["Fabric", "Quilt", "Forge", "NeoForge"],
    mc: "1.21.1",
    desc: "大幅減少伺服器與用戶端方塊狀態記憶體佔用",
    deps: ["cloth-config"]
  },
  {
    id: "luckperms",
    published: "2017-03-15",
    updated: "2026-11-02",
    name: "LuckPerms",
    author: "Luck",
    downloads: 4200000,
    dlText: "4.2M",
    latest: "5.4.150",
    loaders: ["Paper"],
    mc: "1.21.4",
    desc: "權限群組管理外掛",
    deps: []
  },
  {
    id: "chunky",
    published: "2020-05-20",
    updated: "2026-10-18",
    name: "Chunky",
    author: "pop4959",
    downloads: 3100000,
    dlText: "3.1M",
    latest: "1.4.28",
    loaders: ["Paper"],
    mc: "1.21.4",
    desc: "預先生成世界區塊，降低玩家探索時的負載",
    deps: []
  }
];

export const DEFAULT_PROPERTIES = [
  { key: "server-port", cat: "基本設定", type: "text", def: "25565", val: "25565", desc: "伺服器監聽的 TCP 連接埠 (1–65534)" },
  { key: "motd", cat: "基本設定", type: "text", def: "A Minecraft Server", val: "Survival Paper 1.21.4 Community", desc: "多人遊戲伺服器清單顯示的歡迎標語" },
  { key: "max-players", cat: "基本設定", type: "text", def: "20", val: "20", desc: "同時可連線的最大玩家人數" },
  { key: "white-list", cat: "基本設定", type: "boolean", def: "false", val: "true", desc: "啟用後僅允許白名單玩家連線" },
  { key: "online-mode", cat: "基本設定", type: "boolean", def: "true", val: "true", desc: "向 Mojang 驗證正版玩家帳號" },
  { key: "gamemode", cat: "遊戲設定", type: "options", options: ["survival", "creative", "adventure", "spectator"], def: "survival", val: "survival", desc: "新加入玩家的預設遊戲模式" },
  { key: "difficulty", cat: "遊戲設定", type: "options", options: ["peaceful", "easy", "normal", "hard"], def: "easy", val: "hard", desc: "遊戲難度等級" },
  { key: "pvp", cat: "遊戲設定", type: "boolean", def: "true", val: "true", desc: "是否允許玩家之間互相攻擊" },
  { key: "allow-flight", cat: "遊戲設定", type: "boolean", def: "false", val: "false", desc: "是否允許玩家在生存模式使用飛行外掛／模組" },
  { key: "level-name", cat: "世界設定", type: "text", def: "world", val: "world", desc: "主世界存檔資料夾名稱" },
  { key: "view-distance", cat: "世界設定", type: "text", def: "10", val: "12", desc: "伺服器傳送給玩家的視距區塊半徑 (2–32)" },
  { key: "simulation-distance", cat: "世界設定", type: "text", def: "10", val: "10", desc: "實體與紅石模擬更新的區塊半徑" },
  { key: "sync-chunk-writes", cat: "世界設定", type: "boolean", def: "true", val: "true", desc: "同步寫入區塊資料以降低當機損毀風險" },
  { key: "enable-rcon", cat: "遠端與進階", type: "boolean", def: "false", val: "false", desc: "是否啟用 RCON 遠端主控台協定" },
  { key: "rcon.password", cat: "遠端與進階", type: "text", def: "", val: "", desc: "RCON 遠端連線密碼（啟用 RCON 時建議至少 8 字元）" }
];

export const SYSTEM_MEMORY_MB = 16384;

export function createInitialState() {
  return {
    activePage: "create",
    activeModal: null,
    serversRoot: "C:\\Minecraft\\servers",
    selectedServerId: null,
    createNameManuallyEdited: false,
    customJvmArgs: null,
    installedJavas: [
      { major: 21, detailedVersion: "21.0.6", vendor: "Eclipse Adoptium", path: "C:\\Program Files\\Eclipse Adoptium\\jdk-21.0.6\\bin\\java.exe", wingetId: "EclipseAdoptium.Temurin.21.JDK", available: "21.0.7" },
      { major: 17, detailedVersion: "17.0.14", vendor: "Microsoft Build of OpenJDK", path: "C:\\Program Files\\Microsoft\\jdk-17.0.14\\bin\\java.exe", wingetId: "Microsoft.OpenJDK.17", available: null },
      { major: 8, detailedVersion: "1.8.0_441", vendor: "Oracle Corporation", path: "C:\\Program Files\\Java\\jre1.8.0_441\\bin\\java.exe", wingetId: null, available: null }
    ],
    sortState: {
      servers: { key: "name", dir: "asc" },
      localMods: { key: "name", dir: "asc" }
    },
    prefs: {
      autoUpdate: true,
      soundEffects: true,
      theme: "system",
      accent: "#005FB8",
      isCustomAccent: false,
      autoBackupBeforeStart: false,
      retention: 10
    },
    servers: [
      {
        id: "Survival-Paper",
        name: "Survival-Paper",
        version: "1.21.4",
        loader: "Paper",
        loaderVersion: "212",
        javaPath: "",
        backupIntervalHours: 6,
        running: true,
        ready: true,
        sizeBytes: 342000000,
        size: "326.1 MB",
        created: "2025-10-08 19:20",
        modified: "2026-11-14 12:30",
        backupPath: "D:\\MC-Backups\\Survival-Paper",
        relPath: "Survival-Paper",
        minMem: 1024,
        maxMem: 4096,
        javaMajor: 21,
        uptimeSec: 6138,
        ramUsage: "2,418 MB",
        backups: [
          { fileName: "backup-Survival-Paper-20261114-110000.zip", size: "184.2 MB", created: "2026-11-14 11:00" },
          { fileName: "backup-Survival-Paper-20261113-220000.zip", size: "182.9 MB", created: "2026-11-13 22:00" },
          { fileName: "backup-Survival-Paper-20261112-220000.zip", size: "180.4 MB", created: "2026-11-12 22:00" }
        ],
        onlinePlayers: ["Colin_TW", "AlexBuilder"],
        consoleLogs: [
          "[10:50:12] [Server thread/INFO]: Starting minecraft server version 1.21.4 (Paper Build #212)",
          "[10:50:14] [Server thread/INFO]: Preparing level \"world\"",
          "[10:50:15] [Server thread/WARN]: [LuckPerms] 偵測到新版本 5.4.150 可供更新，建議停機後更新。",
          "[10:50:16] [Server thread/INFO]: Done (2.814s)! For help, type \"help\"",
          "[11:04:19] [Server thread/INFO]: Colin_TW joined the game",
          "[11:12:03] [Server thread/ERROR]: [ChunkLoader] 區塊 (14, -8) 讀取逾時，已自動重試並恢復。",
          "[11:18:45] [Server thread/INFO]: AlexBuilder joined the game"
        ],
        cmdHistory: ["list", "save-all"],
        properties: DEFAULT_PROPERTIES.map((p) => ({ ...p })),
        usercache: [
          { name: "Colin_TW", uuid: "c9f1a4b2-3e88-49e2-91a0-8f0123abcd01", expires: "2026-12-14 19:00" },
          { name: "AlexBuilder", uuid: "a204d911-7b3c-4f21-83b1-5c9812efaa12", expires: "2026-12-12 21:15" },
          { name: "SteveRedstone", uuid: "f88c210e-4412-40d9-b008-19bc77de4409", expires: "2026-12-03 14:40" }
        ],
        ops: [
          { name: "Colin_TW", uuid: "c9f1a4b2-3e88-49e2-91a0-8f0123abcd01", level: 4, bypass: true }
        ],
        whitelist: [
          { name: "Colin_TW", uuid: "c9f1a4b2-3e88-49e2-91a0-8f0123abcd01" },
          { name: "AlexBuilder", uuid: "a204d911-7b3c-4f21-83b1-5c9812efaa12" }
        ],
        bannedPlayers: [
          { name: "GrieferX99", uuid: "d10077ac-9831-42f0-991a-001122334455", reason: "惡意破壞公有建築", created: "2026-10-20 22:18" }
        ],
        bannedIps: [
          { ip: "203.0.113.45", reason: "頻繁傳送異常連線封包", created: "2026-10-21 09:05" }
        ]
      },
      {
        id: "Modded-Fabric",
        name: "Modded-Fabric",
        version: "1.21.1",
        loader: "Fabric",
        loaderVersion: "0.16.9",
        javaPath: "",
        backupIntervalHours: 0,
        running: false,
        ready: false,
        sizeBytes: 626000000,
        size: "597.4 MB",
        created: "2026-01-15 16:40",
        modified: "2026-11-13 21:15",
        backupPath: "D:\\MC-Backups\\Modded-Fabric",
        relPath: "Modded-Fabric",
        minMem: 2048,
        maxMem: 6144,
        javaMajor: 21,
        uptimeSec: 0,
        ramUsage: "-",
        backups: [
          { fileName: "backup-Modded-Fabric-20261113-210000.zip", size: "310.5 MB", created: "2026-11-13 21:00" }
        ],
        onlinePlayers: [],
        consoleLogs: ["[系統] 伺服器目前未執行。按下上方「啟動」以啟動伺服器。"],
        cmdHistory: [],
        properties: DEFAULT_PROPERTIES.map((p) =>
          p.key === "server-port" ? { ...p, val: "25566" } : p.key === "motd" ? { ...p, val: "Fabric 1.21.1 Modded World" } : { ...p }
        ),
        usercache: [
          { name: "Colin_TW", uuid: "c9f1a4b2-3e88-49e2-91a0-8f0123abcd01", expires: "2026-12-10 20:00" },
          { name: "SteveRedstone", uuid: "f88c210e-4412-40d9-b008-19bc77de4409", expires: "2026-12-01 12:30" }
        ],
        ops: [{ name: "Colin_TW", uuid: "c9f1a4b2-3e88-49e2-91a0-8f0123abcd01", level: 4, bypass: false }],
        whitelist: [{ name: "Colin_TW", uuid: "c9f1a4b2-3e88-49e2-91a0-8f0123abcd01" }],
        bannedPlayers: [],
        bannedIps: []
      },
      {
        id: "Tech-NeoForge",
        name: "Tech-NeoForge",
        version: "1.21.1",
        loader: "NeoForge",
        loaderVersion: "21.1.121",
        javaPath: "",
        backupIntervalHours: 0,
        running: false,
        ready: false,
        sizeBytes: 1210000000,
        size: "1.13 GB",
        created: "2026-04-02 10:12",
        modified: "2026-11-10 18:05",
        backupPath: "",
        relPath: "Tech-NeoForge",
        minMem: 2048,
        maxMem: 8192,
        javaMajor: 21,
        uptimeSec: 0,
        ramUsage: "-",
        backups: [],
        onlinePlayers: [],
        consoleLogs: ["[系統] 伺服器目前未執行。"],
        crashReport: {
          fileName: "crash-2026-11-10_18.02.11-server.txt",
          time: "2026-11-10 18:02:11",
          summary: "java.lang.OutOfMemoryError: Java heap space\n\tat net.minecraft.server.level.ChunkMap.tick(ChunkMap.java:412)\n\t建議：於「修改記憶體設定」調高 -Xmx 上限或檢查大型模組區塊負載。"
        },
        cmdHistory: [],
        properties: DEFAULT_PROPERTIES.map((p) =>
          p.key === "server-port" ? { ...p, val: "25567" } : { ...p }
        ),
        usercache: [
          { name: "AlexBuilder", uuid: "a204d911-7b3c-4f21-83b1-5c9812efaa12", expires: "2026-12-09 18:05" }
        ],
        ops: [],
        whitelist: [],
        bannedPlayers: [],
        bannedIps: []
      }
    ],
    modsByServer: {
      "Survival-Paper": [
        {
          id: "luckperms",
          name: "LuckPerms",
          version: "5.4.141",
          latestCompat: "5.4.150",
          fileName: "LuckPerms-Bukkit-5.4.141.jar",
          author: "Luck",
          loader: "paper",
          platform: "Modrinth",
          size: "2.1 MB",
          modified: "2026-11-08 21:30",
          enabled: true,
          selected: false,
          desc: "權限群組管理外掛"
        }
      ],
      "Modded-Fabric": [
        {
          id: "fabric-api",
          name: "Fabric API",
          version: "0.114.0+1.21.1",
          latestCompat: "0.115.1+1.21.1",
          fileName: "fabric-api-0.114.0+1.21.1.jar",
          author: "modmuss50",
          loader: "fabric",
          platform: "Modrinth",
          size: "2.3 MB",
          modified: "2026-11-10 20:15",
          enabled: true,
          selected: false,
          desc: "核心與輕量掛鉤 API 模組（所有 Fabric 模組標準相依）"
        },
        {
          id: "lithium",
          name: "Lithium",
          version: "0.13.1",
          latestCompat: "0.13.1",
          fileName: "lithium-fabric-mc1.21.1-0.13.1.jar",
          author: "jellysquid3",
          loader: "fabric",
          platform: "Modrinth",
          size: "684 KB",
          modified: "2026-11-11 19:40",
          enabled: true,
          selected: false,
          desc: "通用遊戲邏輯、實體 AI 與區塊物理效能最佳化"
        },
        {
          id: "spark",
          name: "spark",
          version: "1.10.109",
          latestCompat: "1.10.109",
          fileName: "spark-1.10.109-fabric.jar.disabled",
          author: "Luck",
          loader: "fabric",
          platform: "Modrinth",
          size: "1.4 MB",
          modified: "2026-11-08 15:20",
          enabled: false,
          selected: false,
          desc: "CPU、記憶體分析器（目前改名為 .jar.disabled 停用中）"
        }
      ],
      "Tech-NeoForge": [
        {
          id: "jei",
          name: "Just Enough Items (JEI)",
          version: "19.21.0.247",
          latestCompat: "19.21.0.247",
          fileName: "jei-1.21.1-neoforge-19.21.0.247.jar",
          author: "mezz",
          loader: "neoforge",
          platform: "Modrinth",
          size: "1.5 MB",
          modified: "2026-11-05 14:10",
          enabled: true,
          selected: false,
          desc: "物品配方與合成表查詢核心模組"
        }
      ]
    },
    selectedOnlineModId: null,
    installQueue: []
  };
}

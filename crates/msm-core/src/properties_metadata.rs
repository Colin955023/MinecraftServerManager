//! server.properties 官方屬性中繼資料（分類、預設值、繁體中文說明、型別與列舉選項）。

/// 屬性編輯控制項類型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PropertyControlKind {
    Boolean,
    Enum,
    Text,
}

/// 單一 server.properties 屬性的中繼資料。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PropertyMeta {
    pub key: &'static str,
    pub category: &'static str,
    pub default_value: &'static str,
    pub description: &'static str,
    pub is_boolean: bool,
    pub options: &'static [&'static str],
}

impl PropertyMeta {
    #[must_use]
    pub const fn control_kind(&self) -> PropertyControlKind {
        if self.is_boolean {
            PropertyControlKind::Boolean
        } else if !self.options.is_empty() {
            PropertyControlKind::Enum
        } else {
            PropertyControlKind::Text
        }
    }
}

/// 未知或自訂屬性的分類名稱。
pub const CUSTOM_PROPERTY_CATEGORY: &str = "自訂屬性";

/// 所有分類名稱（依顯示順序排列）。
pub const PROPERTY_CATEGORIES: &[&str] = &[
    "基本設定",
    "遊戲設定",
    "世界設定",
    "網路與安全",
    "遠端與進階",
    CUSTOM_PROPERTY_CATEGORY,
];

/// 「常用設定」分頁已獨立呈現的 15 項核心鍵值。
pub const COMMON_PROPERTY_KEYS: &[&str] = &[
    "motd",
    "server-port",
    "max-players",
    "difficulty",
    "gamemode",
    "pvp",
    "online-mode",
    "white-list",
    "allow-flight",
    "enable-command-block",
    "hardcore",
    "view-distance",
    "simulation-distance",
    "level-name",
    "level-seed",
];

const DIFFICULTY_OPTS: &[&str] = &["peaceful", "easy", "normal", "hard"];
const GAMEMODE_OPTS: &[&str] = &["survival", "creative", "adventure", "spectator"];
const LEVEL_TYPE_OPTS: &[&str] = &[
    "minecraft:normal",
    "minecraft:flat",
    "minecraft:large_biomes",
    "minecraft:amplified",
];
const COMPRESSION_OPTS: &[&str] = &["deflate", "lz4", "none"];

/// 全部已知官方 server.properties 屬性定義表。
pub const KNOWN_PROPERTIES: &[PropertyMeta] = &[
    PropertyMeta {
        key: "accepts-transfers",
        category: "網路與安全",
        default_value: "false",
        description: "是否允許伺服器端接受以 Transfer 封包作為登入請求的傳入連線 (false/true)",
        is_boolean: true,
        options: &[],
    },
    PropertyMeta {
        key: "allow-flight",
        category: "遊戲設定",
        default_value: "false",
        description: "是否允許玩家在生存模式下飛行 (false/true)，若設為 true，安裝飛行模組的玩家可飛行",
        is_boolean: true,
        options: &[],
    },
    PropertyMeta {
        key: "allow-nether",
        category: "遊戲設定",
        default_value: "true",
        description: "是否允許玩家進入地獄（下界）(true/false)，設為 false 時無法通過地獄傳送門",
        is_boolean: true,
        options: &[],
    },
    PropertyMeta {
        key: "allowed-connection-ids",
        category: "網路與安全",
        default_value: "",
        description: "限制連線至伺服器所需的連線 ID 清單（以逗號分隔，留空則不限制）",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "broadcast-console-to-ops",
        category: "遊戲設定",
        default_value: "true",
        description: "是否向所有線上 OP 送出主控台所執行指令的輸出 (true/false)",
        is_boolean: true,
        options: &[],
    },
    PropertyMeta {
        key: "broadcast-rcon-to-ops",
        category: "遊戲設定",
        default_value: "true",
        description: "是否向所有線上 OP 送出透過 RCON 執行指令的輸出 (true/false)",
        is_boolean: true,
        options: &[],
    },
    PropertyMeta {
        key: "bug-report-link",
        category: "基本設定",
        default_value: "",
        description: "伺服器回報錯誤的 URL，會顯示於中斷連線畫面",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "chat-spam-threshold-seconds",
        category: "遊戲設定",
        default_value: "10",
        description: "伺服器踢出聊天訊息傳送過於頻繁之玩家的時間門檻值（秒，0 為不限制）",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "command-spam-threshold-seconds",
        category: "遊戲設定",
        default_value: "10",
        description: "伺服器踢出指令傳送過於頻繁之玩家的時間門檻值（秒，0 為不限制）",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "debug",
        category: "遠端與進階",
        default_value: "false",
        description: "是否啟用伺服器除錯模式 (false/true) [Paper 專有]",
        is_boolean: true,
        options: &[],
    },
    PropertyMeta {
        key: "difficulty",
        category: "遊戲設定",
        default_value: "easy",
        description: "定義伺服器的遊戲難度 (peaceful/easy/normal/hard)",
        is_boolean: false,
        options: DIFFICULTY_OPTS,
    },
    PropertyMeta {
        key: "enable-code-of-conduct",
        category: "遠端與進階",
        default_value: "false",
        description: "是否啟用行為準則顯示 (false/true)",
        is_boolean: true,
        options: &[],
    },
    PropertyMeta {
        key: "enable-command-block",
        category: "遊戲設定",
        default_value: "false",
        description: "是否啟用指令方塊 (false/true)",
        is_boolean: true,
        options: &[],
    },
    PropertyMeta {
        key: "enable-jmx-monitoring",
        category: "遠端與進階",
        default_value: "false",
        description: "是否啟用 JMX 監控 (false/true)",
        is_boolean: true,
        options: &[],
    },
    PropertyMeta {
        key: "enable-legacy-status",
        category: "基本設定",
        default_value: "true",
        description: "是否啟用 1.7 之前的舊版伺服器狀態與 ping 回應協定 (true/false)",
        is_boolean: true,
        options: &[],
    },
    PropertyMeta {
        key: "enable-query",
        category: "遠端與進階",
        default_value: "false",
        description: "是否允許使用 GameSpy4 協定的伺服器監聽器 (false/true)",
        is_boolean: true,
        options: &[],
    },
    PropertyMeta {
        key: "enable-rcon",
        category: "遠端與進階",
        default_value: "false",
        description: "是否允許遠端存取伺服器主控台 (false/true)",
        is_boolean: true,
        options: &[],
    },
    PropertyMeta {
        key: "enable-status",
        category: "基本設定",
        default_value: "true",
        description: "使伺服器在伺服器清單中顯示為線上 (true/false)",
        is_boolean: true,
        options: &[],
    },
    PropertyMeta {
        key: "enforce-secure-profile",
        category: "網路與安全",
        default_value: "true",
        description: "要求玩家必須具有 Mojang 簽章的公開金鑰才能進入伺服器 (true/false)",
        is_boolean: true,
        options: &[],
    },
    PropertyMeta {
        key: "enforce-whitelist",
        category: "基本設定",
        default_value: "false",
        description: "在伺服器上強制執行白名單 (false/true)",
        is_boolean: true,
        options: &[],
    },
    PropertyMeta {
        key: "entity-broadcast-range-percentage",
        category: "遠端與進階",
        default_value: "100",
        description: "實體廣播範圍百分比 (10-1000)",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "force-gamemode",
        category: "遊戲設定",
        default_value: "false",
        description: "是否強制玩家加入時切換為預設遊戲模式 (false/true)",
        is_boolean: true,
        options: &[],
    },
    PropertyMeta {
        key: "function-permission-level",
        category: "遊戲設定",
        default_value: "2",
        description: "設定函式解析時的權限等級 (0-4)",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "gamemode",
        category: "遊戲設定",
        default_value: "survival",
        description: "定義新玩家的預設遊戲模式 (survival/creative/adventure/spectator)",
        is_boolean: false,
        options: GAMEMODE_OPTS,
    },
    PropertyMeta {
        key: "generate-structures",
        category: "世界設定",
        default_value: "true",
        description: "定義是否生成結構（如村莊、神殿）(true/false)",
        is_boolean: true,
        options: &[],
    },
    PropertyMeta {
        key: "generator-settings",
        category: "世界設定",
        default_value: "{}",
        description: "自訂世界的生成設定（JSON 格式）",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "hardcore",
        category: "遊戲設定",
        default_value: "false",
        description: "是否啟用極限模式 (false/true)",
        is_boolean: true,
        options: &[],
    },
    PropertyMeta {
        key: "hide-online-players",
        category: "基本設定",
        default_value: "false",
        description: "是否在伺服器清單中隱藏線上玩家清單 (false/true)",
        is_boolean: true,
        options: &[],
    },
    PropertyMeta {
        key: "initial-disabled-packs",
        category: "世界設定",
        default_value: "",
        description: "建立世界時要停用的資料包名稱（逗號分隔）",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "initial-enabled-packs",
        category: "世界設定",
        default_value: "vanilla",
        description: "建立世界時要啟用的資料包名稱（逗號分隔）",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "level-name",
        category: "世界設定",
        default_value: "world",
        description: "世界名稱及其資料夾名稱（預設：world）",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "level-seed",
        category: "世界設定",
        default_value: "",
        description: "世界種子碼，留空則隨機生成",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "level-type",
        category: "世界設定",
        default_value: "minecraft:normal",
        description: "世界生成類型 ID（例如：minecraft:normal、minecraft:flat 等）",
        is_boolean: false,
        options: LEVEL_TYPE_OPTS,
    },
    PropertyMeta {
        key: "log-ips",
        category: "網路與安全",
        default_value: "true",
        description: "是否在伺服器記錄檔中記錄玩家 IP (true/false)",
        is_boolean: true,
        options: &[],
    },
    PropertyMeta {
        key: "management-server-allowed-origins",
        category: "遠端與進階",
        default_value: "",
        description: "管理端伺服器允許的跨來源請求（CORS Origins，逗號分隔）",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "management-server-enabled",
        category: "遠端與進階",
        default_value: "false",
        description: "是否啟用 Minecraft 伺服器管理協定（管理端伺服器）(false/true)",
        is_boolean: true,
        options: &[],
    },
    PropertyMeta {
        key: "management-server-host",
        category: "遠端與進階",
        default_value: "localhost",
        description: "管理端協定接聽的主機位址（預設：localhost）",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "management-server-port",
        category: "遠端與進階",
        default_value: "0",
        description: "管理端協定接聽的通訊埠（0 為隨機指派）",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "management-server-secret",
        category: "遠端與進階",
        default_value: "",
        description: "管理端連線 Authorization 認證金鑰（40 字元英數字）",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "management-server-tls-enabled",
        category: "遠端與進階",
        default_value: "true",
        description: "管理端協定是否啟用 TLS 加密傳輸 (true/false)",
        is_boolean: true,
        options: &[],
    },
    PropertyMeta {
        key: "management-server-tls-keystore",
        category: "遠端與進階",
        default_value: "",
        description: "管理端 TLS 憑證庫檔案路徑 (keystore)",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "management-server-tls-keystore-password",
        category: "遠端與進階",
        default_value: "",
        description: "管理端 TLS 憑證庫存取密碼",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "max-chained-neighbor-updates",
        category: "遠端與進階",
        default_value: "1000000",
        description: "限制連鎖方塊更新的數量（負數為無限制）",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "max-players",
        category: "基本設定",
        default_value: "20",
        description: "伺服器最大玩家數量 (0-2147483647)",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "max-tick-time",
        category: "遠端與進階",
        default_value: "60000",
        description: "每個 tick 花費的最大毫秒數（-1 可停用監視逾時）",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "max-world-size",
        category: "世界設定",
        default_value: "29999984",
        description: "世界邊界的最大半徑 (1-29999984)",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "motd",
        category: "基本設定",
        default_value: "A Minecraft Server",
        description: "伺服器清單顯示的訊息，支援樣式代碼",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "network-compression-threshold",
        category: "網路與安全",
        default_value: "256",
        description: "網路壓縮門檻值（-1 為停用壓縮）",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "online-mode",
        category: "基本設定",
        default_value: "true",
        description: "是否啟用線上驗證（正版驗證）(true/false)",
        is_boolean: true,
        options: &[],
    },
    PropertyMeta {
        key: "op-permission-level",
        category: "遊戲設定",
        default_value: "4",
        description: "OP 管理員的預設權限等級 (0-4)",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "pause-when-empty-seconds",
        category: "遠端與進階",
        default_value: "60",
        description: "伺服器無人時自動停止計算的等待秒數（負數為不停止）",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "player-idle-timeout",
        category: "遊戲設定",
        default_value: "0",
        description: "玩家閒置踢出時間（分鐘，0 為不踢出）",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "prevent-proxy-connections",
        category: "網路與安全",
        default_value: "false",
        description: "是否阻止代理或 VPN 連線 (false/true)",
        is_boolean: true,
        options: &[],
    },
    PropertyMeta {
        key: "pvp",
        category: "遊戲設定",
        default_value: "true",
        description: "是否啟用玩家對戰 (PVP) (true/false)",
        is_boolean: true,
        options: &[],
    },
    PropertyMeta {
        key: "query.port",
        category: "遠端與進階",
        default_value: "25565",
        description: "GameSpy4 查詢監聽通訊埠 (1-65534)",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "rate-limit",
        category: "網路與安全",
        default_value: "0",
        description: "玩家送出封包的速率限制（0 為無限制）",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "rcon.password",
        category: "遠端與進階",
        default_value: "",
        description: "RCON 遠端存取的密碼",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "rcon.port",
        category: "遠端與進階",
        default_value: "25575",
        description: "RCON 遠端存取的通訊埠 (1-65534)",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "region-file-compression",
        category: "網路與安全",
        default_value: "deflate",
        description: "區域檔案壓縮演算法 (deflate/lz4/none)",
        is_boolean: false,
        options: COMPRESSION_OPTS,
    },
    PropertyMeta {
        key: "require-resource-pack",
        category: "遠端與進階",
        default_value: "false",
        description: "是否強制玩家使用伺服器資源包 (false/true)",
        is_boolean: true,
        options: &[],
    },
    PropertyMeta {
        key: "resource-pack",
        category: "遠端與進階",
        default_value: "",
        description: "資源包下載 URL（直連）",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "resource-pack-id",
        category: "遠端與進階",
        default_value: "",
        description: "資源包的 UUID",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "resource-pack-prompt",
        category: "遠端與進階",
        default_value: "",
        description: "自訂資源包提示訊息",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "resource-pack-sha1",
        category: "遠端與進階",
        default_value: "",
        description: "資源包的 SHA-1 雜湊值",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "server-ip",
        category: "基本設定",
        default_value: "",
        description: "伺服器繫結 IP（建議留空以繫結全部介面）",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "server-port",
        category: "基本設定",
        default_value: "25565",
        description: "伺服器監聽通訊埠 (1-65534，預設：25565)",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "simulation-distance",
        category: "世界設定",
        default_value: "10",
        description: "模擬距離區塊半徑 (2-32)",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "spawn-monsters",
        category: "遊戲設定",
        default_value: "true",
        description: "是否生成怪物 (true/false)",
        is_boolean: true,
        options: &[],
    },
    PropertyMeta {
        key: "spawn-protection",
        category: "遊戲設定",
        default_value: "16",
        description: "重生點保護半徑（0 為停用）",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "status-heartbeat-interval",
        category: "遠端與進階",
        default_value: "0",
        description: "管理端伺服器向連線用戶端傳送心跳通知的間隔（秒，0 為停用）",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "sync-chunk-writes",
        category: "世界設定",
        default_value: "true",
        description: "是否啟用同步寫入區塊資料 (true/false)",
        is_boolean: true,
        options: &[],
    },
    PropertyMeta {
        key: "text-filtering-config",
        category: "網路與安全",
        default_value: "",
        description: "文字過濾設定檔路徑",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "text-filtering-version",
        category: "網路與安全",
        default_value: "0",
        description: "文字過濾設定格式版本（0 或 1）",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "use-native-transport",
        category: "網路與安全",
        default_value: "true",
        description: "是否使用 Linux 專用網路最佳化 (true/false)",
        is_boolean: true,
        options: &[],
    },
    PropertyMeta {
        key: "view-distance",
        category: "世界設定",
        default_value: "10",
        description: "伺服器視距區塊半徑 (2-32)",
        is_boolean: false,
        options: &[],
    },
    PropertyMeta {
        key: "white-list",
        category: "基本設定",
        default_value: "false",
        description: "是否啟用白名單 (false/true)",
        is_boolean: true,
        options: &[],
    },
];

/// server.properties 中繼資料查詢工具。
pub struct ServerPropertiesMetadata;

impl ServerPropertiesMetadata {
    /// 依鍵名（不分大小寫）查詢官方屬性中繼資料。
    #[must_use]
    pub fn find(key: &str) -> Option<&'static PropertyMeta> {
        KNOWN_PROPERTIES
            .iter()
            .find(|meta| meta.key.eq_ignore_ascii_case(key))
    }

    /// 判斷是否屬於「常用設定」分頁的鍵值。
    #[must_use]
    pub fn is_common_key(key: &str) -> bool {
        COMMON_PROPERTY_KEYS
            .iter()
            .any(|k| k.eq_ignore_ascii_case(key))
    }

    /// 取得屬性分類名稱（未知鍵歸入「自訂屬性」）。
    #[must_use]
    pub fn category_of(key: &str) -> &'static str {
        Self::find(key).map_or(CUSTOM_PROPERTY_CATEGORY, |m| m.category)
    }

    /// 取得屬性說明文字。
    #[must_use]
    pub fn description_of(key: &str) -> String {
        Self::find(key).map_or_else(
            || format!("自訂或未知的伺服器屬性：{key}"),
            |m| m.description.to_owned(),
        )
    }
}

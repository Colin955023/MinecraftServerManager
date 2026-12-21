//! 視覺化 `server.properties` 表單模型、讀寫與進階屬性編輯輔助。

use std::collections::BTreeMap;
use std::path::Path;

use msm_core::{
    CoreResult, PROPERTY_CATEGORIES, PropertiesDocumentCodec, PropertyControlKind,
    ServerPropertiesMetadata,
};
use msm_infra::config::ServerPropertiesStore;

/// 讀取伺服器 server.properties 文字內容供編輯器顯示。
pub fn load_properties_text(server_dir: &Path) -> CoreResult<String> {
    let props = ServerPropertiesStore::load(server_dir)?;
    if props.is_empty() {
        return Ok(String::new());
    }
    Ok(PropertiesDocumentCodec::serialize(&props, None))
}

/// 解析、驗證並原子寫入 server.properties。
pub fn save_properties_text(server_dir: &Path, raw_text: &str) -> CoreResult<usize> {
    let parsed = PropertiesDocumentCodec::parse(raw_text);
    let count = parsed.len();
    ServerPropertiesStore::save(server_dir, &parsed, true)?;
    Ok(count)
}

/// 視覺化 server.properties 表單模型（與原始純文字雙向無損同步，保留註解與未列出欄位）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerPropertiesForm {
    pub server_port: String,
    pub max_players: String,
    pub motd: String,
    pub gamemode_index: i32, // 0=survival, 1=creative, 2=adventure, 3=spectator
    pub difficulty_index: i32, // 0=peaceful, 1=easy, 2=normal, 3=hard
    pub online_mode: bool,
    pub white_list: bool,
    pub pvp: bool,
    pub allow_flight: bool,
    pub enable_command_block: bool,
    pub hardcore: bool,
    pub view_distance: String,
    pub simulation_distance: String,
    pub level_name: String,
    pub level_seed: String,
}

impl Default for ServerPropertiesForm {
    fn default() -> Self {
        Self {
            server_port: "25565".to_owned(),
            max_players: "20".to_owned(),
            motd: "A Minecraft Server".to_owned(),
            gamemode_index: 0,
            difficulty_index: 1,
            online_mode: true,
            white_list: false,
            pvp: true,
            allow_flight: false,
            enable_command_block: false,
            hardcore: false,
            view_distance: "10".to_owned(),
            simulation_distance: "10".to_owned(),
            level_name: "world".to_owned(),
            level_seed: String::new(),
        }
    }
}

impl ServerPropertiesForm {
    pub fn from_raw(raw: &str) -> Self {
        let doc = PropertiesDocumentCodec::parse(raw);
        let get = |k: &str, def: &str| {
            doc.get(k)
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| def.to_owned())
        };
        let get_bool = |k: &str, def: bool| {
            doc.get(k)
                .map(|v| v.trim().eq_ignore_ascii_case("true"))
                .unwrap_or(def)
        };
        let gamemode_index = match doc.get("gamemode").map(|s| s.trim()).unwrap_or("survival") {
            "creative" | "1" => 1,
            "adventure" | "2" => 2,
            "spectator" | "3" => 3,
            _ => 0,
        };
        let difficulty_index = match doc.get("difficulty").map(|s| s.trim()).unwrap_or("easy") {
            "peaceful" | "0" => 0,
            "normal" | "2" => 2,
            "hard" | "3" => 3,
            _ => 1,
        };
        Self {
            server_port: get("server-port", "25565"),
            max_players: get("max-players", "20"),
            motd: doc
                .get("motd")
                .map_or("A Minecraft Server", |v| v.as_str())
                .to_owned(),
            gamemode_index,
            difficulty_index,
            online_mode: get_bool("online-mode", true),
            white_list: get_bool("white-list", false),
            pvp: get_bool("pvp", true),
            allow_flight: get_bool("allow-flight", false),
            enable_command_block: get_bool("enable-command-block", false),
            hardcore: get_bool("hardcore", false),
            view_distance: get("view-distance", "10"),
            simulation_distance: get("simulation-distance", "10"),
            level_name: get("level-name", "world"),
            level_seed: doc.get("level-seed").map_or("", |v| v.as_str()).to_owned(),
        }
    }

    pub fn apply_to_raw(&self, raw: &str) -> String {
        let gamemode = match self.gamemode_index {
            1 => "creative",
            2 => "adventure",
            3 => "spectator",
            _ => "survival",
        };
        let difficulty = match self.difficulty_index {
            0 => "peaceful",
            2 => "normal",
            3 => "hard",
            _ => "easy",
        };
        let b = |v: bool| if v { "true" } else { "false" };
        let updates: [(&str, &str); 15] = [
            ("server-port", self.server_port.trim()),
            ("max-players", self.max_players.trim()),
            ("motd", self.motd.as_str()),
            ("gamemode", gamemode),
            ("difficulty", difficulty),
            ("online-mode", b(self.online_mode)),
            ("white-list", b(self.white_list)),
            ("pvp", b(self.pvp)),
            ("allow-flight", b(self.allow_flight)),
            ("enable-command-block", b(self.enable_command_block)),
            ("hardcore", b(self.hardcore)),
            ("view-distance", self.view_distance.trim()),
            ("simulation-distance", self.simulation_distance.trim()),
            ("level-name", self.level_name.trim()),
            ("level-seed", self.level_seed.as_str()),
        ];

        let mut remaining: BTreeMap<&str, &str> = updates.into_iter().collect();
        let mut out_lines: Vec<String> = Vec::new();
        for line in raw.lines() {
            let trimmed = line.trim_start();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('!') {
                out_lines.push(line.to_owned());
                continue;
            }
            if let Some((k, _)) = line.split_once('=') {
                let key = k.trim();
                if let Some(new_val) = remaining.remove(key) {
                    out_lines.push(format!("{key}={new_val}"));
                    continue;
                }
            }
            out_lines.push(line.to_owned());
        }
        for (k, v) in updates {
            if remaining.remove(k).is_some() {
                out_lines.push(format!("{k}={v}"));
            }
        }
        let mut joined = out_lines.join("\n");
        if !joined.is_empty() && !joined.ends_with('\n') {
            joined.push('\n');
        }
        joined
    }
}

/// 進階 server.properties 圖形化列項目（排除常用設定後的全部官方與自訂屬性）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdvancedPropertyEntry {
    pub key: String,
    pub category: String,
    pub description: String,
    pub value: String,
    /// 0 = 文字／數字、1 = 布林開關、2 = 列舉下拉選單。
    pub control_kind: i32,
    pub bool_value: bool,
    pub options: Vec<String>,
    pub option_index: i32,
}

/// 依 server.properties 原文建構進階圖形化屬性清單：
/// 僅列出檔案中實際存在且非「常用設定」的鍵；有官方歸類者歸入對應分類，未歸類者一律歸入「自訂屬性」，
/// 確保「常用設定 + 進階設定」的屬性總數與檔案實際屬性數量完全一致。
pub fn build_advanced_property_entries(raw: &str) -> Vec<AdvancedPropertyEntry> {
    let doc = PropertiesDocumentCodec::parse(raw);
    let mut entries: Vec<AdvancedPropertyEntry> = Vec::new();

    for (k, v) in &doc {
        if ServerPropertiesMetadata::is_common_key(k) {
            continue;
        }
        if let Some(meta) = ServerPropertiesMetadata::find(k) {
            let (control_kind, bool_value, options, option_index) = match meta.control_kind() {
                PropertyControlKind::Boolean => {
                    (1, v.trim().eq_ignore_ascii_case("true"), Vec::new(), 0)
                }
                PropertyControlKind::Enum => {
                    let opts: Vec<String> = meta.options.iter().map(|s| (*s).to_owned()).collect();
                    let idx = opts
                        .iter()
                        .position(|o| o.eq_ignore_ascii_case(v.trim()))
                        .unwrap_or(0) as i32;
                    (2, false, opts, idx)
                }
                PropertyControlKind::Text => (0, false, Vec::new(), 0),
            };
            entries.push(AdvancedPropertyEntry {
                key: k.clone(),
                category: meta.category.to_owned(),
                description: meta.description.to_owned(),
                value: v.clone(),
                control_kind,
                bool_value,
                options,
                option_index,
            });
        } else {
            entries.push(AdvancedPropertyEntry {
                key: k.clone(),
                category: msm_core::CUSTOM_PROPERTY_CATEGORY.to_owned(),
                description: ServerPropertiesMetadata::description_of(k),
                value: v.clone(),
                control_kind: 0,
                bool_value: false,
                options: Vec::new(),
                option_index: 0,
            });
        }
    }

    entries.sort_by(|a, b| {
        let cat_rank = |c: &str| {
            PROPERTY_CATEGORIES
                .iter()
                .position(|&x| x == c)
                .unwrap_or(PROPERTY_CATEGORIES.len())
        };
        cat_rank(&a.category)
            .cmp(&cat_rank(&b.category))
            .then_with(|| a.key.cmp(&b.key))
    });
    entries
}

/// 將進階圖形化屬性的修改合併回 server.properties 原文（保留註解與既有鍵順序）。
pub fn apply_advanced_property_entries_to_raw(
    raw: &str,
    entries: &[AdvancedPropertyEntry],
) -> String {
    let mut updates: BTreeMap<&str, String> = BTreeMap::new();
    for entry in entries {
        let val = match entry.control_kind {
            1 => {
                if entry.bool_value {
                    "true".to_owned()
                } else {
                    "false".to_owned()
                }
            }
            2 => entry
                .options
                .get(entry.option_index.max(0) as usize)
                .cloned()
                .unwrap_or_else(|| entry.value.clone()),
            _ => entry.value.clone(),
        };
        updates.insert(entry.key.as_str(), val);
    }

    let mut remaining = updates.clone();
    let mut out_lines: Vec<String> = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('!') {
            out_lines.push(line.to_owned());
            continue;
        }
        if let Some((k, _)) = line.split_once('=') {
            let key = k.trim();
            if let Some(new_val) = remaining.remove(key) {
                out_lines.push(format!("{key}={new_val}"));
                continue;
            }
        }
        out_lines.push(line.to_owned());
    }
    for (k, v) in remaining {
        // 僅在值與官方預設不同時補寫，避免不必要地塞滿預設鍵；若已有值則會於上方原地更新
        let default_v = ServerPropertiesMetadata::find(k).map_or("", |m| m.default_value);
        if v != default_v {
            out_lines.push(format!("{k}={v}"));
        }
    }
    let mut joined = out_lines.join("\n");
    if !joined.is_empty() && !joined.ends_with('\n') {
        joined.push('\n');
    }
    joined
}

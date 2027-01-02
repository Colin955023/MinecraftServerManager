use std::collections::BTreeMap;
use std::path::Path;

use msm_core::{
    CUSTOM_PROPERTY_CATEGORY, CUSTOM_PROPERTY_CATEGORY_EN, CoreResult, PROPERTY_CATEGORIES,
    PROPERTY_CATEGORIES_EN, PropertiesDocumentCodec, PropertyControlKind, ServerPropertiesMetadata,
};
use msm_infra::config::ServerPropertiesStore;

pub fn load_properties_text(server_dir: &Path) -> CoreResult<String> {
    let props = ServerPropertiesStore::load(server_dir)?;
    if props.is_empty() {
        return Ok(String::new());
    }
    Ok(PropertiesDocumentCodec::serialize(&props, None))
}

pub fn save_properties_text(server_dir: &Path, raw_text: &str) -> CoreResult<usize> {
    save_properties_text_for_language(server_dir, raw_text, crate::i18n::is_english_active())
}

pub fn save_properties_text_for_language(
    server_dir: &Path,
    raw_text: &str,
    is_english: bool,
) -> CoreResult<usize> {
    let parsed = PropertiesDocumentCodec::parse(raw_text);
    let count = parsed.len();
    ServerPropertiesStore::save_for_language(server_dir, &parsed, true, is_english)?;
    Ok(count)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerPropertiesForm {
    pub server_port: String,
    pub max_players: String,
    pub motd: String,
    pub gamemode_index: i32,
    pub difficulty_index: i32,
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

        rewrite_properties_lines(raw, &updates, false)
    }
}

fn rewrite_properties_lines<'a>(
    raw: &str,
    ordered_updates: &[(&'a str, &'a str)],
    skip_default_for_new: bool,
) -> String {
    let mut remaining: BTreeMap<&'a str, &'a str> = ordered_updates.iter().copied().collect();
    let mut handled_keys: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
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
                handled_keys.insert(key);
                out_lines.push(PropertiesDocumentCodec::format_entry(key, new_val));
                continue;
            }
            if handled_keys.contains(key) {
                continue;
            }
        }
        out_lines.push(line.to_owned());
    }
    for (k, v) in ordered_updates {
        if remaining.remove(k).is_some() {
            if skip_default_for_new {
                let default_v = ServerPropertiesMetadata::find(k).map_or("", |m| m.default_value);
                if *v == default_v {
                    continue;
                }
            }
            out_lines.push(PropertiesDocumentCodec::format_entry(k, v));
        }
    }
    let mut joined = out_lines.join("\n");
    if !joined.is_empty() && !joined.ends_with('\n') {
        joined.push('\n');
    }
    joined
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdvancedPropertyEntry {
    pub key: String,
    pub category: String,
    pub description: String,
    pub value: String,
    pub control_kind: i32,
    pub bool_value: bool,
    pub options: Vec<String>,
    pub option_index: i32,
}

pub fn build_advanced_property_entries(raw: &str) -> Vec<AdvancedPropertyEntry> {
    let is_en = crate::i18n::is_english_active();
    let categories = if is_en {
        PROPERTY_CATEGORIES_EN
    } else {
        PROPERTY_CATEGORIES
    };
    let custom_category = if is_en {
        CUSTOM_PROPERTY_CATEGORY_EN
    } else {
        CUSTOM_PROPERTY_CATEGORY
    };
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
                category: meta.category_for(is_en).to_owned(),
                description: meta.description_for(is_en).to_owned(),
                value: v.clone(),
                control_kind,
                bool_value,
                options,
                option_index,
            });
        } else {
            entries.push(AdvancedPropertyEntry {
                key: k.clone(),
                category: custom_category.to_owned(),
                description: ServerPropertiesMetadata::description_of_for_language(k, is_en),
                value: v.clone(),
                control_kind: 0,
                bool_value: false,
                options: Vec::new(),
                option_index: 0,
            });
        }
    }

    entries.sort_by_cached_key(|a| {
        let rank = categories
            .iter()
            .position(|&x| x == a.category)
            .unwrap_or(categories.len());
        (rank, a.key.clone())
    });
    entries
}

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

    let ordered: Vec<(&str, &str)> = updates.iter().map(|(k, v)| (*k, v.as_str())).collect();
    rewrite_properties_lines(raw, &ordered, true)
}

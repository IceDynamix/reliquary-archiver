use std::sync::OnceLock;

use reliquary::resource::excel::{
    AvatarConfigMap, AvatarExRankConfigMap, AvatarSkillTreeConfigMap, EquipmentConfigMap, ItemConfigMap, MultiplePathAvatarConfigMap,
    RelicConfigMap, RelicMainAffixConfigMap, RelicSetConfigMap, RelicSubAffixConfigMap,
};
use reliquary::resource::text_map::TextMap;
use tracing::instrument;

pub struct Database {
    pub avatar_config: AvatarConfigMap,
    pub avatar_ex_rank_config: AvatarExRankConfigMap,
    pub avatar_skill_tree_config: AvatarSkillTreeConfigMap,
    pub equipment_config: EquipmentConfigMap,
    pub item_config: ItemConfigMap,
    pub multipath_avatar_config: MultiplePathAvatarConfigMap,
    pub relic_config: RelicConfigMap,
    pub relic_set_config: RelicSetConfigMap,
    pub relic_main_affix_config: RelicMainAffixConfigMap,
    pub relic_sub_affix_config: RelicSubAffixConfigMap,
    pub text_map: TextMap,
    /// The game's text in Simplified Chinese, for the names the warp screen shows when the
    /// interface speaks Chinese
    #[cfg(feature = "warps")]
    pub text_map_chs: TextMap,
}

pub fn get_database() -> &'static Database {
    static DATABASE: OnceLock<Database> = OnceLock::new();
    DATABASE.get_or_init(Database::new)
}

impl Default for Database {
    fn default() -> Self {
        Self::new()
    }
}

/// Parses a config file that the build script wrote to OUT_DIR
macro_rules! config {
    ($file:literal) => {
        serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/", $file))).unwrap()
    };
}

impl Database {
    /// Trailblazer avatar ids start here, one for each path and gender
    const FIRST_TRAILBLAZER_ID: u32 = 8000;

    #[instrument(name = "config_map")]
    pub fn new() -> Self {
        Database {
            avatar_config: config!("AvatarConfig.json"),
            avatar_ex_rank_config: config!("AvatarExRankConfig.json"),
            avatar_skill_tree_config: config!("AvatarSkillTreeConfig.json"),
            equipment_config: config!("EquipmentConfig.json"),
            item_config: config!("ItemConfig.json"),
            multipath_avatar_config: config!("MultiplePathAvatarConfig.json"),
            relic_config: config!("RelicConfig.json"),
            relic_set_config: config!("RelicSetConfig.json"),
            relic_main_affix_config: config!("RelicMainAffixConfig.json"),
            relic_sub_affix_config: config!("RelicSubAffixConfig.json"),
            text_map: config!("TextMapEN.json"),
            #[cfg(feature = "warps")]
            text_map_chs: config!("TextMapCHS.json"),
        }
    }

    /// The English name of a character or light cone that can be pulled from a warp
    pub fn warp_item_name(&self, item_id: u32) -> Option<String> {
        let name = match self.equipment_config.get(&item_id) {
            Some(cfg) => cfg.EquipmentName.lookup(&self.text_map).map(|s| s.to_string()),
            None => self.lookup_avatar_name(item_id),
        }?;
        Some(without_markup(&name))
    }

    /// The Simplified Chinese name of a character or light cone that can be pulled from a warp,
    /// for the window when it speaks Chinese. None when the data doesn't know the item; a
    /// trailblazer is named 开拓者 rather than the text map's `{NICKNAME}` placeholder
    #[cfg(feature = "warps")]
    pub fn warp_item_name_zh(&self, item_id: u32) -> Option<String> {
        let name = match self.equipment_config.get(&item_id) {
            Some(cfg) => cfg.EquipmentName.lookup(&self.text_map_chs).map(|s| s.to_string()),
            None if Self::is_trailblazer(item_id) => Some("开拓者".to_owned()),
            None => self.avatar_config.get(&item_id)?.AvatarName.lookup(&self.text_map_chs).map(|s| s.to_string()),
        }?;
        Some(without_markup(&name))
    }

    /// The star rating of a character or light cone that can be pulled from a warp
    pub fn warp_item_rarity(&self, item_id: u32) -> Option<u8> {
        let rarity = match self.equipment_config.get(&item_id) {
            Some(cfg) => cfg.Rarity.as_str(),
            None => self.avatar_config.get(&item_id)?.Rarity.as_str(),
        };
        // "CombatPowerLightconeRarity5", "CombatPowerAvatarRarityType4" and so on
        let stars = rarity.rsplit_once("Rarity")?.1.trim_start_matches("Type");
        stars.parse().ok().filter(|stars| (1..=5).contains(stars))
    }

    /// Whether the item is a light cone rather than a character
    pub fn is_light_cone(&self, item_id: u32) -> bool {
        self.equipment_config.get(&item_id).is_some()
    }

    /// Whether the avatar is one of the trailblazers
    pub fn is_trailblazer(avatar_id: u32) -> bool {
        avatar_id >= Self::FIRST_TRAILBLAZER_ID
    }

    pub(crate) fn lookup_avatar_name(&self, avatar_id: u32) -> Option<String> {
        if avatar_id == 0 {
            return None;
        }

        if Self::is_trailblazer(avatar_id) {
            Some("Trailblazer".to_owned())
        } else {
            let cfg = self.avatar_config.get(&avatar_id)?;
            cfg.AvatarName.lookup(&self.text_map).map(|s| s.to_string())
        }
    }
}

/// A name without the game's markup, like "Silver Wolf LV.<unbreak>999</unbreak>"
fn without_markup(name: &str) -> String {
    let mut plain = String::with_capacity(name.len());
    let mut in_tag = false;
    for c in name.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            c if !in_tag => plain.push(c),
            _ => {}
        }
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "warps")]
    #[test]
    fn warped_items_have_chinese_names_as_well_as_english() {
        let db = get_database();
        assert_eq!(db.warp_item_name(1006).as_deref(), Some("Silver Wolf"));
        assert_eq!(db.warp_item_name_zh(1006).as_deref(), Some("银狼"));
        assert_eq!(db.warp_item_name_zh(1003).as_deref(), Some("姬子"));
        assert_eq!(db.warp_item_name_zh(23000).as_deref(), Some("银河铁道之夜"));
        // A trailblazer is named rather than showing the text map's `{NICKNAME}` placeholder
        assert_eq!(db.warp_item_name_zh(8001).as_deref(), Some("开拓者"));
        // Chinese names lose the game's markup too
        for id in [1006, 1003, 1506, 23000] {
            let name = db.warp_item_name_zh(id).unwrap_or_default();
            assert!(!name.contains('<') && !name.contains('>'), "markup left in {name:?}");
        }
    }
}

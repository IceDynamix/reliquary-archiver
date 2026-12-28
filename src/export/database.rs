use std::collections::HashMap;
use std::sync::OnceLock;

use reliquary::resource::excel::{
    AvatarConfigMap, AvatarExRankConfigMap, AvatarSkillTreeConfigMap, EquipmentConfigMap, ItemConfigMap, MultiplePathAvatarConfigMap,
    RelicConfigMap, RelicMainAffixConfigMap, RelicSubAffixConfigMap,
};
use tracing::instrument;

pub struct Database {
    pub avatar_config: AvatarConfigMap,
    pub avatar_ex_rank_config: AvatarExRankConfigMap,
    pub avatar_skill_tree_config: AvatarSkillTreeConfigMap,
    pub equipment_config: EquipmentConfigMap,
    pub item_config: ItemConfigMap,
    pub multipath_avatar_config: MultiplePathAvatarConfigMap,
    pub relic_config: RelicConfigMap,
    pub relic_main_affix_config: RelicMainAffixConfigMap,
    pub relic_sub_affix_config: RelicSubAffixConfigMap,
    /// The English names of the characters and light cones, without the trailblazers
    names: HashMap<u32, String>,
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
            relic_main_affix_config: config!("RelicMainAffixConfig.json"),
            relic_sub_affix_config: config!("RelicSubAffixConfig.json"),
            // Written by `locales/names.py`
            names: serde_json::from_str(include_str!("../../locales/names/en.json")).unwrap(),
        }
    }

    /// The English name of a character or light cone that can be pulled from a warp. `None` for one
    /// that's newer than the names
    pub fn warp_item_name(&self, item_id: u32) -> Option<String> {
        self.names.get(&item_id).cloned()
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
}

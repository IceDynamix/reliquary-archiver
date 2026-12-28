use reliquary::network::command::proto::Avatar::Avatar as ProtoCharacter;
use reliquary::network::command::proto::AvatarPathData::AvatarPathData;
use reliquary::network::command::proto::ConfirmRelicBoxScRsp::ConfirmRelicBoxScRsp;
use reliquary::network::command::proto::DoGachaScRsp::DoGachaScRsp;
use reliquary::network::command::proto::Equipment::Equipment as ProtoLightCone;
use reliquary::network::command::proto::GetAuthkeyScRsp::GetAuthkeyScRsp;
use reliquary::network::command::proto::GetAvatarDataScRsp::GetAvatarDataScRsp;
use reliquary::network::command::proto::GetBagScRsp::GetBagScRsp;
use reliquary::network::command::proto::GetGachaInfoScRsp::GetGachaInfoScRsp;
use reliquary::network::command::proto::GetRelicBoxDataScRsp::GetRelicBoxDataScRsp;
use reliquary::network::command::proto::Material::Material as ProtoMaterial;
use reliquary::network::command::proto::OpenRelicBoxScRsp::OpenRelicBoxScRsp;
use reliquary::network::command::proto::PlayerGetTokenScRsp::PlayerGetTokenScRsp;
use reliquary::network::command::proto::PlayerLoginScRsp::PlayerLoginScRsp;
use reliquary::network::command::proto::PlayerSyncScNotify::PlayerSyncScNotify;
use reliquary::network::command::proto::Relic::Relic as ProtoRelic;
use reliquary::network::command::proto::SetAvatarEnhancedIdScRsp::SetAvatarEnhancedIdScRsp;
use tracing::{debug, info, warn};

use super::OptimizerExporter;
use crate::export::database::Database;
use crate::export::fribbels::converters::*;
use crate::export::fribbels::events::{CaptureEvent, Pull, PulledItem};
use crate::export::fribbels::models::*;
use crate::export::gacha::{Authkey, Banner, WARP_HISTORY_APP};

/// The standard banner, which every account has and which features its whole pool
const STANDARD_BANNER: u32 = 1001;

impl OptimizerExporter {
    pub(super) fn handle_token(&mut self, token: PlayerGetTokenScRsp) {
        self.uid = Some(token.uid);
    }

    pub(super) fn handle_login(&mut self, login: PlayerLoginScRsp) {
        self.gacha.oneric_shards = login.basic_info.oneric_shard_count;
        self.gacha.stellar_jade = login.basic_info.stellar_jade_count;
    }

    /// Converts the items and stores them, returning what was stored
    fn ingest_items(
        &mut self,
        relics: &[ProtoRelic],
        light_cones: &[ProtoLightCone],
        materials: &[ProtoMaterial],
    ) -> (Vec<Relic>, Vec<LightCone>, Vec<Material>) {
        let relics: Vec<Relic> = relics.iter().filter_map(|r| export_proto_relic(self.database, r)).collect();
        for relic in &relics {
            self.relics.insert(relic._uid, relic.clone());
        }

        let light_cones: Vec<LightCone> = light_cones
            .iter()
            .filter_map(|equip| export_proto_light_cone(self.database, equip))
            .collect();
        for light_cone in &light_cones {
            self.light_cones.insert(light_cone._uid, light_cone.clone());
        }

        let materials: Vec<Material> = materials.iter().filter_map(|m| export_proto_material(self.database, m)).collect();
        for material in &materials {
            self.materials.insert(material.id, material.clone());
        }

        (relics, light_cones, materials)
    }

    pub(super) fn handle_inventory(&mut self, bag: GetBagScRsp) {
        let (relics, light_cones, materials) = self.ingest_items(&bag.relic_list, &bag.equipment_list, &bag.material_list);

        info!(num = relics.len(), "found relics");
        info!(num = light_cones.len(), "found light cones");
        info!(num = materials.len(), "found materials");
    }

    pub(super) fn ingest_character(&mut self, proto_character: &ProtoCharacter) {
        self.multipath_base_avatars
            .insert(proto_character.base_avatar_id, proto_character.clone());

        // Try to resolve any multipath characters that have this as their base avatar.
        for unresolved_avatar_id in self.unresolved_multipath_characters.clone().iter() {
            self.resolve_multipath_character(*unresolved_avatar_id);
        }
    }

    pub(super) fn ingest_multipath_character(&mut self, proto_multipath_character: &AvatarPathData) -> Option<Character> {
        let Some(character) = export_proto_multipath_character(self.database, proto_multipath_character) else {
            warn!(
                avatar_id = proto_multipath_character.avatar_id,
                "multipath character config not found, skipping"
            );
            return None;
        };

        let character_id = character.id;

        if Database::is_trailblazer(character_id) {
            // Each path has a trailblazer of either gender: Stelle on even ids, Caelus on odd ones
            self.trailblazer = Some(if character_id % 2 == 0 { "Stelle" } else { "Caelus" });
        }

        self.characters.insert(character_id, character);

        let resolved = self.resolve_multipath_character(character_id);
        if resolved.is_none() {
            debug!(avatar_id = character_id, "multipath character not resolved");
            self.unresolved_multipath_characters.insert(character_id);
        }

        resolved
    }

    pub(super) fn handle_characters(&mut self, characters: GetAvatarDataScRsp) {
        info!(num = characters.avatar_list.len(), "found characters");
        for character in characters.avatar_list {
            self.ingest_character(&character);
        }

        info!(num = characters.avatar_path_data_info_list.len(), "found multipath characters");
        for multipath_avatar_info in characters.avatar_path_data_info_list {
            self.ingest_multipath_character(&multipath_avatar_info);
        }
    }

    fn get_multipath_base_id(&self, avatar_id: u32) -> u32 {
        self.database
            .multipath_avatar_config
            .get(&avatar_id)
            .map(|cfg| cfg.BaseAvatarID)
            .unwrap_or(avatar_id)
    }

    /// Fills in the level and ascension of a character, which are stored in its base avatar
    pub(super) fn resolve_multipath_character(&mut self, character_id: u32) -> Option<Character> {
        let base_avatar_id = self.get_multipath_base_id(character_id);
        let Some(character) = self.characters.get_mut(&character_id) else {
            warn!(avatar_id = character_id, "multipath character not found");
            return None;
        };

        let base_avatar = self.multipath_base_avatars.get(&base_avatar_id)?;
        character.level = base_avatar.level;
        character.ascension = base_avatar.promotion;

        self.unresolved_multipath_characters.remove(&character_id);

        Some(character.clone())
    }

    pub(super) fn handle_player_sync(&mut self, sync: PlayerSyncScNotify) -> Vec<CaptureEvent> {
        let mut events = Vec::new();

        let (relics, light_cones, materials) = self.ingest_items(&sync.relic_list, &sync.equipment_list, &sync.material_list);

        if !relics.is_empty() {
            info!(num = relics.len(), "found updated relics");
            events.push(CaptureEvent::RelicsChanged(relics));
        }

        if !light_cones.is_empty() {
            info!(num = light_cones.len(), "found updated light cones");
            events.push(CaptureEvent::LightConesChanged(light_cones));
        }

        if !materials.is_empty() {
            info!(num = materials.len(), "found updated materials");
            events.push(CaptureEvent::MaterialsChanged(materials));
        }

        if let Some(basic_info) = sync.basic_info.into_option() {
            self.gacha.oneric_shards = basic_info.oneric_shard_count;
            self.gacha.stellar_jade = basic_info.stellar_jade_count;

            events.push(CaptureEvent::FundsChanged(self.gacha));
        }

        if !sync.del_relic_list.is_empty() {
            info!(num = sync.del_relic_list.len(), "found deleted relics");
            for del_relic in sync.del_relic_list.iter() {
                if self.relics.remove(del_relic).is_none() {
                    warn!(uid = &del_relic, "del_relic not found");
                }
            }

            events.push(CaptureEvent::RelicsDeleted(sync.del_relic_list));
        }

        if !sync.del_equipment_list.is_empty() {
            info!(num = sync.del_equipment_list.len(), "found deleted light cones");
            for del_light_cone in sync.del_equipment_list.iter() {
                if self.light_cones.remove(del_light_cone).is_none() {
                    warn!(uid = &del_light_cone, "del_light_cone not found");
                }
            }

            events.push(CaptureEvent::LightConesDeleted(sync.del_equipment_list));
        }

        let mut updated_characters = Vec::new();

        if let Some(avatar_sync) = sync.avatar_sync.into_option() {
            for avatar in avatar_sync.avatar_list {
                self.ingest_character(&avatar)
            }

            for multipath_avatar_info in avatar_sync.avatar_path_data_info_list {
                if let Some(character) = self.ingest_multipath_character(&multipath_avatar_info) {
                    updated_characters.push(character);
                } else {
                    warn!(avatar_id = multipath_avatar_info.avatar_id, "multipath character not resolved");
                }
            }
        }

        if !updated_characters.is_empty() {
            info!(num = updated_characters.len(), "found updated characters");
            events.push(CaptureEvent::CharactersChanged(updated_characters));
        }

        events
    }

    pub(super) fn handle_set_avatar_enhanced(&mut self, set_avatar_enhanced: SetAvatarEnhancedIdScRsp) -> Option<CaptureEvent> {
        let Some(character) = self.characters.get_mut(&set_avatar_enhanced.growth_avatar_id) else {
            warn!(
                avatar_id = set_avatar_enhanced.growth_avatar_id,
                "character not found when setting enhanced id, skipping"
            );
            return None;
        };

        character.ability_version = set_avatar_enhanced.skilltree_version;

        Some(CaptureEvent::CharactersChanged(vec![character.clone()]))
    }

    /// The banners that are up, sent when the warp screen opens
    pub(super) fn handle_gacha_info(&mut self, gacha_info: GetGachaInfoScRsp) -> CaptureEvent {
        let banners: Vec<Banner> = gacha_info.gacha_info_list.iter().map(Banner::from_proto).collect();
        for banner in &banners {
            let banner_type = match banner.gacha_id {
                STANDARD_BANNER => BannerType::Standard,
                _ if banner.rate_up.iter().any(|&item_id| self.database.is_light_cone(item_id)) => BannerType::LightCone,
                _ => BannerType::Character,
            };

            self.banners.insert(banner.gacha_id, BannerInfo {
                rate_up_item_list: banner.rate_up.clone(),
                banner_type,
            });
        }
        CaptureEvent::Banners(banners)
    }

    /// The authkey the game asks for when its warp history page opens. It asks for others, for its
    /// surveys at login for one, which aren't the warp history's
    pub(super) fn handle_authkey(&mut self, response: GetAuthkeyScRsp) -> Option<CaptureEvent> {
        if response.retcode != 0 || response.auth_appid != WARP_HISTORY_APP || response.authkey.is_empty() {
            return None;
        }
        Some(CaptureEvent::WarpAuthkey(Authkey(response.authkey)))
    }

    /// The pull, with what's known of its banner and items. The optimizer only gets a pity from it
    /// with all of that known
    pub(super) fn handle_gacha(&mut self, gacha: DoGachaScRsp) -> Option<CaptureEvent> {
        // A refused request pulled nothing
        if gacha.retcode != 0 || gacha.gacha_item_list.is_empty() {
            return None;
        }
        let banner = self.banners.get(&gacha.gacha_id).cloned();
        if banner.is_none() {
            warn!(
                gacha_id = gacha.gacha_id,
                "gacha info not found, the optimizer won't get this pull's pity"
            );
        }
        let items = gacha
            .gacha_item_list
            .iter()
            .map(|item| {
                let item_id = item.gacha_item.item_id;
                let rarity = self.database.warp_item_rarity(item_id);
                if rarity.is_none() {
                    warn!(
                        item_id,
                        "pulled an item of unknown rarity, the optimizer won't get this pull's pity"
                    );
                }
                PulledItem { item_id, rarity }
            })
            .collect();
        Some(CaptureEvent::Pulled(Pull {
            gacha_id: gacha.gacha_id,
            // The response carries the counter the account's next warp request will send, one more
            // than this request's
            request_no: gacha.next_gacha_random.checked_sub(1),
            captured_at: jiff::Timestamp::now(),
            banner,
            items,
        }))
    }

    /// The response lists every relic the event has given so far
    pub(super) fn handle_relic_box_data(&mut self, data: GetRelicBoxDataScRsp) -> Vec<CaptureEvent> {
        self.recon_relics = data.relic_id_list;
        self.recon_relics
            .iter()
            .map(|&relic_id| CaptureEvent::RelicBox(RelicBoxEvent::Add { relic_id }))
            .collect()
    }

    pub(super) fn handle_relic_box_open(&mut self, relic_box: OpenRelicBoxScRsp) -> Option<CaptureEvent> {
        if relic_box.relic_id == 0 {
            let Some(relic) = export_proto_box_relic(self.database, &relic_box.box_relic) else {
                warn!("Failed to parse relic recon relic");
                return None;
            };
            Some(CaptureEvent::RelicBox(RelicBoxEvent::Open { relic }))
        } else {
            self.recon_relics.push(relic_box.relic_id);
            Some(CaptureEvent::RelicBox(RelicBoxEvent::Add {
                relic_id: relic_box.relic_id,
            }))
        }
    }

    pub(super) fn handle_relic_box_confirm(&mut self, _confirm: ConfirmRelicBoxScRsp) -> Option<CaptureEvent> {
        Some(CaptureEvent::RelicBox(RelicBoxEvent::Confirmed))
    }
}

//! What the capture learns about an account, and the optimizer's websocket protocol as a view of it.
//!
//! A [`CaptureEvent`] is a fact: the account warped, its relics changed. The exporter reports
//! every one, whoever wants it. The optimizer's protocol ([`OptimizerEvent`]) is one consumer: it
//! sends a selection of those facts, in its own shapes, by [`OptimizerEvent::project`]. Both come
//! from the table at the bottom, where every fact says what it is on the wire or that it stays
//! `internal`, so a fact can't be added without deciding.

use serde::Serialize;
use serde_with::{DisplayFromStr, serde_as};

use super::models::*;
use crate::export::gacha::{Authkey, Banner};

/// Writes [`CaptureEvent`], [`OptimizerEvent`] and [`OptimizerEvent::project`] from a table of
/// facts, one per line, each ending in `;`:
///
/// - `Fact(Type) => WireName;` sends the fact as it is, borrowed, under `WireName`. Attributes
///   after the name (`#[serde_as(...)]`) go on the wire variant's field, which is `&Type`.
/// - `Fact(Type) => WireName(WireType) via function;` sends what `function(&Type) ->
///   Option<WireType>` makes of it, or nothing when it makes nothing.
/// - `Fact(Type) => internal;` or `Fact => internal;` never sends it.
///
/// Doc comments before a fact are the fact's.
macro_rules! capture_events {
    // A fact without data, kept from the wire
    (@read [$(#[$doc:meta])* $fact:ident => internal; $($rest:tt)*]
        [$($facts:tt)*] [$($wire:tt)*] [$($arms:tt)*]) => {
        capture_events!(@read [$($rest)*]
            [$($facts)* $(#[$doc])* $fact,]
            [$($wire)*]
            [$($arms)* CaptureEvent::$fact => None,]);
    };

    // A fact kept from the wire
    (@read [$(#[$doc:meta])* $fact:ident($ty:ty) => internal; $($rest:tt)*]
        [$($facts:tt)*] [$($wire:tt)*] [$($arms:tt)*]) => {
        capture_events!(@read [$($rest)*]
            [$($facts)* $(#[$doc])* $fact($ty),]
            [$($wire)*]
            [$($arms)* CaptureEvent::$fact(_) => None,]);
    };

    // A fact the wire gets something worked out from
    (@read [$(#[$doc:meta])* $fact:ident($ty:ty) => $name:ident($wire_ty:ty) via $via:path; $($rest:tt)*]
        [$($facts:tt)*] [$($wire:tt)*] [$($arms:tt)*]) => {
        capture_events!(@read [$($rest)*]
            [$($facts)* $(#[$doc])* $fact($ty),]
            [$($wire)* #[doc = concat!("Worked out from [`CaptureEvent::", stringify!($fact), "`]")] $name($wire_ty),]
            [$($arms)* CaptureEvent::$fact(fact) => $via(fact).map(OptimizerEvent::$name),]);
    };

    // A fact sent as it is
    (@read [$(#[$doc:meta])* $fact:ident($ty:ty) => $name:ident $(#[$field:meta])*; $($rest:tt)*]
        [$($facts:tt)*] [$($wire:tt)*] [$($arms:tt)*]) => {
        capture_events!(@read [$($rest)*]
            [$($facts)* $(#[$doc])* $fact($ty),]
            [$($wire)* #[doc = concat!("[`CaptureEvent::", stringify!($fact), "`], as it is")] $name($(#[$field])* &'a $ty),]
            [$($arms)* CaptureEvent::$fact(fact) => Some(OptimizerEvent::$name(fact)),]);
    };

    // Every fact read: the facts, the wire's messages, and the projection between them
    (@read [] [$($facts:tt)*] [$($wire:tt)*] [$($arms:tt)*]) => {
        /// Something the capture learned about an account
        #[derive(Debug, Clone)]
        pub enum CaptureEvent {
            $($facts)*
        }

        /// A message of the optimizer's websocket protocol, borrowing from the fact it shows
        #[serde_as]
        #[derive(Serialize, Debug)]
        #[serde(tag = "event", content = "data")]
        pub enum OptimizerEvent<'a> {
            $($wire)*
        }

        impl<'a> OptimizerEvent<'a> {
            /// What the optimizer is sent of `event`, if anything
            pub fn project(event: &'a CaptureEvent) -> Option<Self> {
                match event {
                    $($arms)*
                }
            }
        }
    };

    // The table, as written
    ($($table:tt)*) => {
        capture_events!(@read [$($table)*] [] [] []);
    };
}

capture_events! {
    /// The account logged in, on a connection of its own or one another account used
    LoggedIn => internal;
    /// Everything the export needs has arrived: the whole export, once per login
    Initialized(Export) => InitialScan;
    /// The account warped
    Pulled(Pull) => GachaResult(GachaResult) via gacha_result;
    FundsChanged(GachaFunds) => UpdateGachaFunds;
    MaterialsChanged(Vec<Material>) => UpdateMaterials;
    LightConesChanged(Vec<LightCone>) => UpdateLightCones;
    RelicsChanged(Vec<Relic>) => UpdateRelics;
    CharactersChanged(Vec<Character>) => UpdateCharacters;
    /// Relics gone, by unique id
    RelicsDeleted(Vec<u32>) => DeleteRelics #[serde_as(as = "&Vec<DisplayFromStr>")];
    /// Light cones gone, by unique id
    LightConesDeleted(Vec<u32>) => DeleteLightCones #[serde_as(as = "&Vec<DisplayFromStr>")];
    RelicBox(RelicBoxEvent) => RelicBox;
    /// The banners that are up, sent when the warp screen opens
    Banners(Vec<Banner>) => internal;
    /// The authkey the warp history opens with: never sent to clients, it reads the account's history
    WarpAuthkey(Authkey) => internal;
}

/// One warp request: a single pull or a ten-pull
#[derive(Debug, Clone)]
pub struct Pull {
    pub gacha_id: u32,
    /// The account's warp request counter, sent with the request
    pub request_no: Option<u32>,
    /// When the capture saw it, on this computer's clock
    pub captured_at: jiff::Timestamp,
    /// What the banner features and what kind it is, when the capture saw the banner
    pub banner: Option<BannerInfo>,
    /// What was pulled, in the order the game listed it
    pub items: Vec<PulledItem>,
}

#[derive(Debug, Clone, Copy)]
pub struct PulledItem {
    pub item_id: u32,
    /// Its star rating, when the game data knows the item
    pub rarity: Option<u8>,
}

/// How a pull moves the optimizer's pity counters. Nothing without the banner or every item's
/// rarity: a wrong pity is worse than none
fn gacha_result(pull: &Pull) -> Option<GachaResult> {
    let banner = pull.banner.as_ref()?;
    let mut result = GachaResult {
        banner_id: pull.gacha_id,
        banner_type: banner.banner_type,
        pity_4: PityUpdate::AddPity { amount: 0 },
        pity_5: PityUpdate::AddPity { amount: 0 },
        pull_results: pull.items.iter().map(|item| item.item_id).collect(),
    };
    for item in &pull.items {
        let next_is_guarantee = !banner.rate_up_item_list.contains(&item.item_id);
        match item.rarity? {
            5 => {
                result.pity_4.increment();
                result.pity_5.reset(next_is_guarantee);
            }
            4 => {
                result.pity_4.reset(next_is_guarantee);
                result.pity_5.increment();
            }
            _ => {
                result.pity_4.increment();
                result.pity_5.increment();
            }
        }
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The wire is the optimizer's protocol: what it's sent mustn't change shape
    #[test]
    fn the_wire_format_stays_the_same() {
        let pull = Pull {
            gacha_id: 2142,
            request_no: Some(1576),
            captured_at: jiff::Timestamp::UNIX_EPOCH,
            banner: Some(BannerInfo {
                rate_up_item_list: vec![1511],
                banner_type: BannerType::Character,
            }),
            items: vec![
                PulledItem {
                    item_id: 1511,
                    rarity: Some(5),
                },
                PulledItem {
                    item_id: 20000,
                    rarity: Some(3),
                },
            ],
        };
        let cases = [
            (
                CaptureEvent::Pulled(pull),
                r#"{"event":"GachaResult","data":{"banner_id":"2142","banner_type":"Character","pity_4":{"kind":"AddPity","amount":2},"pity_5":{"kind":"ResetPity","amount":1,"set_guarantee":false},"pull_results":["1511","20000"]}}"#,
            ),
            (
                CaptureEvent::FundsChanged(GachaFunds {
                    stellar_jade: 160,
                    oneric_shards: 60,
                }),
                r#"{"event":"UpdateGachaFunds","data":{"stellar_jade":160,"oneric_shards":60}}"#,
            ),
            (
                CaptureEvent::MaterialsChanged(vec![Material {
                    id: 2,
                    name: "Credit".into(),
                    count: 5,
                    expire_time: None,
                }]),
                r#"{"event":"UpdateMaterials","data":[{"id":"2","name":"Credit","count":5}]}"#,
            ),
            (
                CaptureEvent::LightConesChanged(vec![LightCone::default()]),
                r#"{"event":"UpdateLightCones","data":[{"id":"0","name":"","level":0,"ascension":0,"superimposition":0,"location":"","lock":false,"_uid":"0"}]}"#,
            ),
            (
                CaptureEvent::RelicsChanged(vec![Relic::default()]),
                r#"{"event":"UpdateRelics","data":[{"set_id":"0","name":"","slot":"","rarity":0,"level":0,"mainstat":"","substats":[],"location":"","lock":false,"discard":false,"_uid":"0"}]}"#,
            ),
            (
                CaptureEvent::RelicsDeleted(vec![1, 2]),
                r#"{"event":"DeleteRelics","data":["1","2"]}"#,
            ),
            (
                CaptureEvent::LightConesDeleted(vec![3]),
                r#"{"event":"DeleteLightCones","data":["3"]}"#,
            ),
            (
                CaptureEvent::RelicBox(RelicBoxEvent::Confirmed),
                r#"{"event":"RelicBox","data":{"kind":"Confirmed"}}"#,
            ),
            (
                CaptureEvent::RelicBox(RelicBoxEvent::Add { relic_id: 5 }),
                r#"{"event":"RelicBox","data":{"kind":"Add","relic_id":"5"}}"#,
            ),
        ];
        for (event, wire) in cases {
            let message = OptimizerEvent::project(&event).expect("sent to the optimizer");
            assert_eq!(serde_json::to_string(&message).unwrap(), wire);
        }

        // Characters are long, their shape is checked against the struct's own serialization
        let characters = vec![Character::default()];
        let event = CaptureEvent::CharactersChanged(characters.clone());
        let sent = serde_json::to_value(OptimizerEvent::project(&event).unwrap()).unwrap();
        assert_eq!(sent["event"], "UpdateCharacters");
        assert_eq!(sent["data"], serde_json::to_value(&characters).unwrap());
    }

    #[test]
    fn what_the_warp_tracker_reads_stays_off_the_wire() {
        assert!(OptimizerEvent::project(&CaptureEvent::WarpAuthkey(Authkey("key".into()))).is_none());
        assert!(OptimizerEvent::project(&CaptureEvent::Banners(Vec::new())).is_none());
    }

    #[test]
    fn a_pull_without_the_banner_or_a_rarity_sends_no_pity() {
        let pull = |banner: bool, rarity| Pull {
            gacha_id: 2142,
            request_no: None,
            captured_at: jiff::Timestamp::UNIX_EPOCH,
            banner: banner.then(|| BannerInfo {
                rate_up_item_list: vec![1511],
                banner_type: BannerType::Character,
            }),
            items: vec![PulledItem { item_id: 1511, rarity }],
        };
        assert!(OptimizerEvent::project(&CaptureEvent::Pulled(pull(true, Some(5)))).is_some());
        assert!(OptimizerEvent::project(&CaptureEvent::Pulled(pull(false, Some(5)))).is_none());
        assert!(OptimizerEvent::project(&CaptureEvent::Pulled(pull(true, None))).is_none());
    }
}

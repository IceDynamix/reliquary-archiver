//! The warp banners baked in at build time, from Star Rail Station's list (see `build.rs`). They
//! show the running banners before the capture has seen them, without an account, and tell which
//! 5 stars past banners featured. What the capture sees of a banner takes their place

use reliquary_archiver::export::gacha::Banner;
use serde::Deserialize;

use super::from_second;

#[derive(Deserialize)]
struct Baked {
    gacha_id: u32,
    rate_up: Vec<u32>,
    begin: i64,
    end: Option<i64>,
}

/// Every banner the game had run when this was built
pub fn banners() -> Vec<Banner> {
    let baked: Vec<Baked> = serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/warp_banners.json"))).unwrap_or_default();
    baked
        .into_iter()
        .map(|banner| Banner {
            gacha_id: banner.gacha_id,
            begin: from_second(banner.begin),
            end: banner.end.map(from_second),
            rate_up: banner.rate_up,
        })
        .collect()
}

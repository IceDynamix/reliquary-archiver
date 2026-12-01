//! What the capture reads of the game's warp banners, shared by the exports and the warp tracker

use reliquary::network::command::proto::GachaInfo::GachaInfo;

/// A banner's rate-up 5 and 4 stars, sorted. The standard banner's is its whole pool
pub fn banner_rate_up(banner: &GachaInfo) -> Vec<u32> {
    let mut rate_up = banner.prize_item_list.clone();
    rate_up.sort_unstable();
    rate_up.dedup();
    rate_up
}

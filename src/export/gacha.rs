//! What the capture reads of the game's warps, shared by the exports and the warp tracker

use jiff::Timestamp;
use reliquary::network::command::proto::GachaInfo::GachaInfo;

/// The web app the game asks an authkey for when it opens the warp history
pub const WARP_HISTORY_APP: &str = "webview_gacha";

/// Banners that stay open (the collaborations') end in 2099 by the game's account: 4082590800. An
/// end past this one means the banner doesn't end
const NEVER_ENDS: i64 = 4_000_000_000;

/// A banner and what it features
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Banner {
    pub gacha_id: u32,
    pub begin: Timestamp,
    /// `None` when the banner doesn't end
    pub end: Option<Timestamp>,
    /// The items with a raised rate, 5 and 4 stars, sorted. The standard banner's is its whole pool
    pub rate_up: Vec<u32>,
}

impl Banner {
    pub fn from_proto(banner: &GachaInfo) -> Banner {
        Banner {
            gacha_id: banner.gacha_id,
            begin: from_second(banner.begin_time),
            // 0 when it doesn't end, or the far future
            end: Some(banner.end_time)
                .filter(|&end| end != 0 && end < NEVER_ENDS)
                .map(from_second),
            rate_up: banner_rate_up(banner),
        }
    }
}

/// A banner's rate-up 5 and 4 stars, sorted. The standard banner's is its whole pool
pub fn banner_rate_up(banner: &GachaInfo) -> Vec<u32> {
    let mut rate_up = banner.prize_item_list.clone();
    rate_up.sort_unstable();
    rate_up.dedup();
    rate_up
}

/// The authkey the game's warp history page opens with. It reads the account's warp history for
/// about a day, so it's kept out of logs: its `Debug` doesn't show it
#[derive(Clone, PartialEq, Eq)]
pub struct Authkey(pub String);

impl std::fmt::Debug for Authkey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Authkey(…)")
    }
}

/// Unix seconds as a time. Out of jiff's range, the nearest it has
pub fn from_second(seconds: i64) -> Timestamp {
    Timestamp::from_second(seconds).unwrap_or(if seconds < 0 { Timestamp::MIN } else { Timestamp::MAX })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_banner_that_stays_open_doesnt_end() {
        let banner = |end_time| {
            Banner::from_proto(&GachaInfo {
                gacha_id: 5001,
                begin_time: 1752253200,
                end_time,
                prize_item_list: vec![1014, 1014],
                ..Default::default()
            })
        };
        assert_eq!(banner(1797969600).end, Some(from_second(1797969600)));
        assert_eq!(banner(4082590800).end, None);
        assert_eq!(banner(0).end, None);
        assert_eq!(banner(0).rate_up, [1014]);
    }

    #[test]
    fn an_authkey_stays_out_of_logs() {
        assert_eq!(format!("{:?}", Authkey("secret".into())), "Authkey(…)");
    }
}

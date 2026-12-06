//! Reads Star Rail Station backups (`starrailstation-backup_….dat`), for history older than the
//! game keeps.
//!
//! A backup is `srs` followed by lz-string's UTF-16 compression of a JSON document. Its profiles
//! are the site's accounts, each with its own pulls. The site doesn't record which game account a
//! profile is, but pull ids end in the last two digits of their account's uid, which tells them
//! apart in most cases.

use super::stats::{Correction, Place, RateUps};
use super::{Pool, Pull, Sources};
use futures::{AsyncRead, AsyncReadExt};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// A Star Rail Station profile and its pulls
#[derive(Clone, Debug)]
pub struct Profile {
    pub key: String,
    pub name: String,
    /// Without a uid, which the profile doesn't know
    pub pulls: Vec<Pull>,
    /// What each banner featured, from the outcomes the site recorded
    pub rate_ups: RateUps,
    /// How all its pull ids end ([`super::id_suffix`]), if they agree
    pub uid_suffix: Option<i64>,
    /// The pity the site gives where its user typed in pulls the history doesn't have, pinned to
    /// pulls by their id ([`manual_corrections`])
    pub corrections: Vec<(Pool, i64, Place, Correction)>,
}

impl Profile {
    /// Whether the pulls can be the account's: their ids end in the uid's last two digits
    pub fn fits(&self, uid: u32) -> bool {
        self.uid_suffix == Some(super::Uid(uid).id_suffix())
    }

    /// The newest pull's time
    pub fn latest(&self) -> Option<jiff::Timestamp> {
        self.pulls.iter().map(|p| p.time).max()
    }
}

pub async fn read<AR: AsyncRead + Unpin>(mut read: AR) -> Result<Vec<Profile>, String> {
    let mut str = String::new();
    read.read_to_string(&mut str).await.map_err(|e| format!("couldn't read it: {e}"))?;
    parse(&str)
}

pub fn parse(text: &str) -> Result<Vec<Profile>, String> {
    let not_a_backup = || "it isn't a Star Rail Station backup".to_string();
    let compressed = text.strip_prefix("srs").ok_or_else(not_a_backup)?;
    let wide = lz_str::decompress_from_utf16(compressed).ok_or_else(not_a_backup)?;
    let json = String::from_utf16(&wide).map_err(|_| not_a_backup())?;
    let root: Value = serde_json::from_str(&json).map_err(|_| not_a_backup())?;

    let stores = root.pointer("/data/stores").and_then(Value::as_object).ok_or_else(not_a_backup)?;
    let names: HashMap<String, String> = root
        .get("profiles")
        .and_then(Value::as_object)
        .map(|profiles| {
            profiles
                .iter()
                .map(|(key, profile)| (key.clone(), profile.get("name").and_then(Value::as_str).unwrap_or(key).to_string()))
                .collect()
        })
        .unwrap_or_default();

    let mut profiles = Vec::new();
    for (store_name, store) in stores {
        let Some(key) = store_name.strip_suffix("_warp-v2") else {
            continue;
        };
        let mut pulls = Vec::new();
        let mut rate_ups = RateUps::new();
        let mut corrections = Vec::new();
        for pool in Pool::ALL {
            let Some(items) = store.get(format!("items_{}", pool.gacha_type())).and_then(Value::as_array) else {
                continue;
            };
            corrections.extend(manual_corrections(items, pool));
            for item in items {
                let Some((pull, result)) = to_pull(item, pool) else {
                    continue;
                };
                // The site records 2 for a won 50/50 and 3 for a guaranteed one, both featured, and
                // 4 for a lost one
                match result {
                    2 | 3 => {
                        rate_ups.entry(pull.gacha_id).or_default().items.insert(pull.item_id);
                    }
                    4 => {
                        rate_ups.entry(pull.gacha_id).or_default().not.insert(pull.item_id);
                    }
                    _ => {}
                }
                pulls.push(pull);
            }
        }
        if pulls.is_empty() {
            continue;
        }
        let suffixes: HashSet<i64> = pulls.iter().filter_map(|p| p.id).map(super::id_suffix).collect();
        let uid_suffix = match suffixes.into_iter().collect::<Vec<_>>()[..] {
            [only] => Some(only),
            _ => None,
        };
        profiles.push(Profile {
            key: key.to_string(),
            name: names.get(key).cloned().unwrap_or_else(|| key.to_string()),
            pulls,
            rate_ups,
            uid_suffix,
            corrections,
        });
    }
    profiles.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(profiles)
}

/// The pity to pin where the site's user typed in pulls by hand, for those that are missing from
/// the history: the 50/50 they lost before the history starts, or pulls older than the game keeps.
///
/// The site keeps such pulls as blank 3 stars without the game's id, slotted in among the real
/// ones, and counts them as pulls. Those aren't kept here: each run of them becomes the pity the
/// site gives the real pull after it, and a run after the last real pull the pity after that one.
/// The site's 4 star counter runs on through blank 3 stars, past what the game allows, so it's
/// only taken where it could be the game's
fn manual_corrections(items: &[Value], pool: Pool) -> Vec<(Pool, i64, Place, Correction)> {
    fn number(item: &Value, name: &str) -> Option<i64> {
        item.get(name)?.as_i64()
    }
    let pity = |item: &Value| -> Option<Correction> {
        let pity4 = number(item, "pity4").filter(|&p| (1..=10).contains(&p)).map(|p| p as u32);
        Some(Correction {
            pity5: Some(number(item, "pity5")?.try_into().ok()?),
            pity4,
            ..Default::default()
        })
    };
    let manual = |item: &Value| item.get("manual").and_then(Value::as_bool) == Some(true);
    if !items.iter().any(manual) {
        return Vec::new();
    }
    // In the order they were made: the site's own count, else its sort key, which counts down
    let mut ordered: Vec<&Value> = items.iter().collect();
    if ordered.iter().all(|item| number(item, "pullNo").is_some()) {
        ordered.sort_by_key(|item| number(item, "pullNo"));
    } else {
        ordered.sort_by_key(|item| std::cmp::Reverse(number(item, "sort")));
    }

    let mut corrections = Vec::new();
    let mut typed_in: Option<&Value> = None;
    let mut last_real: Option<i64> = None;
    for item in ordered {
        if manual(item) {
            typed_in = Some(item);
            continue;
        }
        let Some(id) = item.get("uid").and_then(Value::as_str).and_then(|id| id.parse::<i64>().ok()) else {
            continue;
        };
        if typed_in.take().is_some()
            && let Some(correction) = pity(item)
        {
            corrections.push((pool, id, Place::At, correction));
        }
        last_real = Some(id);
    }
    if let (Some(last), Some(id)) = (typed_in, last_real)
        && let Some(correction) = pity(last)
    {
        corrections.push((pool, id, Place::After, correction));
    }
    corrections
}

fn to_pull(item: &Value, pool: Pool) -> Option<(Pull, i64)> {
    fn number<T: TryFrom<i64>>(item: &Value, name: &str) -> Option<T> {
        item.get(name)?.as_i64()?.try_into().ok()
    }
    // Pulls the user typed in themselves have no id from the game
    if item.get("manual").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let id = item.get("uid")?.as_str()?.parse::<i64>().ok()?;
    let pull = Pull {
        id: Some(id),
        uid: 0,
        pool,
        gacha_id: number(item, "gachaId")?,
        item_id: number(item, "itemId")?,
        rarity: number(item, "rarity")?,
        // Unix milliseconds, kept to the second
        time: super::from_second(number::<i64>(item, "timestamp")?.div_euclid(1000)),
        request_no: None,
        batch_index: 0,
        sources: Sources::SRS,
        row: None,
    };
    Some((pull, number(item, "result").unwrap_or(0)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::executor::block_on;
    use tokio::fs::File;
    use tokio_util::compat::TokioAsyncReadCompatExt;

    #[test]
    fn pulls_typed_in_become_the_pity_of_the_pull_after_them() {
        // As the site keeps them: newest first, blank 3 stars typed in between the first pull and
        // a 5 star, so that it came at 6, and two more after the last real pull
        let item = |no: i64, id: &str, manual: bool, rarity: i64, pity5: i64, pity4: i64| {
            serde_json::json!({
                "uid": id, "itemId": if manual { 0 } else { 1006 }, "timestamp": 1_700_000_000_000i64 + no,
                "gachaId": 2005, "rarity": rarity, "manual": manual, "pity4": pity4, "pity5": pity5,
                "pullNo": no, "result": 0, "sort": 1_000_000_000 - no,
            })
        };
        let items = vec![
            item(9, "102", true, 3, 2, 12),
            item(8, "101", true, 3, 1, 11),
            item(7, "1700000000000000201", false, 3, 1, 1),
            item(6, "1700000000000000101", false, 5, 6, 6),
            item(5, "104", true, 3, 5, 5),
            item(4, "103", true, 3, 4, 4),
            item(3, "102", true, 3, 3, 3),
            item(2, "101", true, 3, 2, 2),
            item(1, "1700000000000000001", false, 3, 1, 1),
        ];
        let corrections = manual_corrections(&items, Pool::Character);
        assert_eq!(corrections, [
            (Pool::Character, 1700000000000000101, Place::At, Correction {
                pity5: Some(6),
                pity4: Some(6),
                ..Default::default()
            }),
            // The site's 4 star counter has run past 10 by then, which the game's can't
            (Pool::Character, 1700000000000000201, Place::After, Correction {
                pity5: Some(2),
                ..Default::default()
            }),
        ]);
        assert!(manual_corrections(&items[2..3], Pool::Character).is_empty());
    }

    /// Reads a real backup, when `SRS_BACKUP` names one
    #[test]
    fn reads_a_real_backup() {
        let Ok(path) = std::env::var("SRS_BACKUP") else {
            return;
        };
        let profiles = block_on(async { read(File::open(&path).compat()).await }).unwrap();
        for profile in &profiles {
            println!(
                "{} {:?}: {} pulls, suffix {:?}, {} banners with rate-ups",
                profile.key,
                profile.name,
                profile.pulls.len(),
                profile.uid_suffix,
                profile.rate_ups.len()
            );
        }
        assert!(profiles.iter().any(|p| !p.pulls.is_empty()));
    }

    #[test]
    fn other_files_are_refused() {
        assert!(parse("{}").is_err());
        assert!(parse("srs not compressed").is_err());
    }
}

/// Checks the stats against what Star Rail Station worked out for the same pulls
#[cfg(test)]
mod agreement {
    use reliquary_archiver::export::database::get_database;

    use super::*;
    use crate::warps::stats::{Outcome, pool_stats};

    #[test]
    fn pity_and_outcomes_agree_with_star_rail_station() {
        let Ok(path) = std::env::var("SRS_BACKUP") else {
            return;
        };
        let text = std::fs::read_to_string(path).unwrap();
        let wide = lz_str::decompress_from_utf16(text.strip_prefix("srs").unwrap()).unwrap();
        let root: Value = serde_json::from_str(&String::from_utf16(&wide).unwrap()).unwrap();
        let profile = parse(&text).unwrap().into_iter().max_by_key(|p| p.pulls.len()).unwrap();
        let store = &root["data"]["stores"][format!("{}_warp-v2", profile.key)];

        let refs: Vec<&Pull> = profile.pulls.iter().collect();
        for pool in Pool::ALL {
            let t = pool.gacha_type();
            let Some(theirs) = store["types"].get(t.to_string()) else {
                continue;
            };
            let ours = pool_stats(pool, &refs, &profile.rate_ups, &Default::default(), true, |item| get_database().warp_item_rarity(item));
            println!(
                "{pool:?}: pity5 {} vs {}, pity4 {} vs {}, guarantee5 {:?} vs {}",
                ours.pity5, theirs["pity5"], ours.pity4, theirs["pity4"], ours.guarantee5, theirs["guarantee5"]
            );
            assert_eq!(i64::from(ours.pity5), theirs["pity5"].as_i64().unwrap(), "{pool:?} 5 star pity");
            assert_eq!(i64::from(ours.pity4), theirs["pity4"].as_i64().unwrap(), "{pool:?} 4 star pity");
            assert_eq!(ours.count5 as i64, theirs["pullCount5"].as_i64().unwrap(), "{pool:?} 5 stars");
            if pool.has_rate_up() {
                assert_eq!(ours.guarantee5, theirs["guarantee5"].as_bool(), "{pool:?} guarantee");
                assert_eq!(ours.played5 as i64, theirs["rateupChallenges"].as_i64().unwrap(), "{pool:?} 50/50s");
                assert_eq!(ours.won5 as i64, theirs["rateupWins"].as_i64().unwrap(), "{pool:?} won");
            }

            // Each 5 star's pity and outcome, oldest first on both sides
            let mut recorded: Vec<&Value> = store[format!("items_{t}")]
                .as_array()
                .unwrap()
                .iter()
                .filter(|i| i["rarity"] == 5)
                .collect();
            recorded.sort_by_key(|i| i["uid"].as_str().unwrap().parse::<i64>().unwrap());
            assert_eq!(recorded.len(), ours.fives.len());
            for (five, theirs) in ours.fives.iter().rev().zip(recorded) {
                assert_eq!(i64::from(five.item_id), theirs["itemId"].as_i64().unwrap());
                assert_eq!(
                    i64::from(five.pity),
                    theirs["pity5"].as_i64().unwrap(),
                    "{pool:?} pity of {} at {}",
                    five.item_id,
                    five.time
                );
                let expected = match theirs["result"].as_i64().unwrap() {
                    2 => Outcome::Won,
                    3 => Outcome::Guaranteed,
                    4 => Outcome::Lost,
                    _ => Outcome::None,
                };
                assert_eq!(five.outcome, expected, "{pool:?} outcome of {} at {}", five.item_id, five.time);
            }
        }
    }
}

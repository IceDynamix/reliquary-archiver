//! Pity and 50/50s, worked out from the pulls in the order they were made.
//!
//! The counters work as the game's do: every pull adds one to both, a 4 star resets the 4 star
//! counter and a 5 star the 5 star one (a 5 star leaves the 4 star counter running). A pull's pity
//! is the count it was made at.
//!
//! A 5 star from a banner with a raised rate either is the featured one (won the 50/50, or came
//! guaranteed after losing the last one) or isn't (lost). Which items a banner features comes from
//! what the capture saw of it, from Star Rail Station's records, or, for 5 stars, from not being one
//! of the standard ones.

use std::collections::{HashMap, HashSet};

use super::{Pool, Pull};

/// The 5 stars the standard warp gives. A lost 50/50 gives one of them, but can give others too, so
/// not being one only suggests a 5 star was featured
pub const STANDARD_FIVE_STARS: [u32; 14] = [
    // Himeko, Welt, Bronya, Gepard, Clara, Yanqing, Bailu
    1003, 1004, 1101, 1104, 1107, 1209, 1211, // Their light cones
    23000, 23002, 23003, 23004, 23005, 23012, 23013,
];

/// How a 4 or 5 star turned out on a banner with a raised rate
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The featured item, on a 50/50
    Won,
    /// Not the featured item, so the next one is guaranteed
    Lost,
    /// The featured item, guaranteed by losing the last 50/50
    Guaranteed,
    /// What the banner featured isn't known
    Unknown,
    /// The banner has no raised rate (standard, departure)
    None,
}

/// A 4 or 5 star and the pity it came at
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Highlight {
    pub item_id: u32,
    pub pity: u32,
    pub outcome: Outcome,
    pub time: jiff::Timestamp,
    /// The game's history has it, it isn't only known from the capture
    pub confirmed: bool,
    /// The pull's row, which corrections are pinned to
    pub row: Option<i64>,
    /// The user's correction to its pity or outcome
    pub correction: Option<Correction>,
}

/// Where a [`Correction`] sits against the pull it's pinned to
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    /// What the pull itself came at: its pity, and how its 50/50 went
    At,
    /// The counters once the pull was made, which the pulls after it count on from
    After,
}

/// A change the user made to what the pulls work out to: for when the history is missing pulls
/// (older than the game keeps, or typed into Star Rail Station by hand), or a 50/50 is known better
/// than the pulls tell. It's pinned to a pull, so pulls kept later still count around it
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Correction {
    /// The 5 and 4 star counters: at the pull, the pity it came at; after it, the pity so far
    pub pity5: Option<u32>,
    pub pity4: Option<u32>,
    /// After the pull: whether the next 5 (4) star is guaranteed to be featured
    pub guarantee5: Option<bool>,
    pub guarantee4: Option<bool>,
    /// At a 4 or 5 star: how its 50/50 went, Won, Lost or Guaranteed
    pub outcome: Option<Outcome>,
}

impl Correction {
    pub fn is_empty(&self) -> bool {
        *self == Correction::default()
    }
}

/// The row [`Corrections`] has for before a pool's first pull: what was carried in
pub const POOL_START: i64 = 0;

/// One pool's corrections, by the row of the pull each is pinned to ([`Pull::row`], or
/// [`POOL_START`] with [`Place::After`]) and where
pub type Corrections = HashMap<(i64, Place), Correction>;

#[derive(Clone, Debug, PartialEq)]
pub struct PoolStats {
    pub pool: Pool,
    pub total: usize,
    /// Pulls since the last 5 star and 4 star
    pub pity5: u32,
    pub pity4: u32,
    /// The next one is guaranteed to be featured, when that's known
    pub guarantee5: Option<bool>,
    pub guarantee4: Option<bool>,
    pub count5: usize,
    pub count4: usize,
    pub avg_pity5: Option<f32>,
    /// 50/50s won and played, over the 5 stars where it's known
    pub won5: usize,
    pub played5: usize,
    /// The 5 stars, newest first
    pub fives: Vec<Highlight>,
    /// The latest pulls, newest first
    pub recent: Vec<RecentPull>,
    /// What the counters were set to before the first pull, when the user said
    pub carried_in: Option<Correction>,
    /// The pulls may not reach back to the account's first warp, and nothing was said of what came
    /// before them: the oldest pity may be short
    pub starts_unknown: bool,
}

impl PoolStats {
    /// Every warp the pool allows is made: there's no next one to count pity or odds for
    pub fn finished(&self) -> bool {
        self.pool.limit().is_some_and(|limit| self.total >= limit as usize)
    }
}

/// One of a pool's latest pulls
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentPull {
    pub pull: Pull,
    /// The count it was made at: the 4 star counter's for a 4 star, the 5 star counter's otherwise
    pub pity: u32,
    pub outcome: Outcome,
    /// The user's correction to its pity or outcome
    pub correction: Option<Correction>,
    /// What the user set the counters to after it
    pub set_after: Option<Correction>,
}

/// What's known of what a banner features
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Featured {
    /// Items it features
    pub items: HashSet<u32>,
    /// Items it gives when a 50/50 is lost
    pub not: HashSet<u32>,
}

/// What banners feature, by banner id
pub type RateUps = HashMap<u32, Featured>;

/// How many of the latest pulls [`PoolStats::recent`] keeps
pub const RECENT: usize = 200;

/// Works out the stats of one pool from its pulls, which can come in any order, with the user's
/// `corrections` to them. The first 50/50 is taken to have been played, not guaranteed, unless a
/// correction says otherwise. `complete` says the pulls reach back to the account's first warp.
/// `rarity` gives an item's star rating, for banners whose list only has some of what they feature
pub fn pool_stats(
    pool: Pool,
    pulls: &[&Pull],
    rate_ups: &RateUps,
    corrections: &Corrections,
    complete: bool,
    rarity: impl Fn(u32) -> Option<u8>,
) -> PoolStats {
    let mut ordered: Vec<&Pull> = pulls.iter().copied().filter(|p| p.pool == pool).collect();
    ordered.sort_by_key(|p| p.sort_key());

    let mut walk = Walk::new(pool, true);
    let carried_in = corrections.get(&(POOL_START, Place::After)).cloned();
    let mut stats = PoolStats {
        pool,
        total: ordered.len(),
        pity5: 0,
        pity4: 0,
        guarantee5: walk.guarantee5,
        guarantee4: walk.guarantee4,
        count5: 0,
        count4: 0,
        avg_pity5: None,
        won5: 0,
        played5: 0,
        fives: Vec::new(),
        recent: Vec::new(),
        starts_unknown: !complete && carried_in.is_none() && !ordered.is_empty(),
        carried_in,
    };
    if let Some(start) = stats.carried_in.clone() {
        set_after(&mut stats, &mut walk, &start);
    }
    let mut pity5_sum = 0u32;
    let recent_from = ordered.len().saturating_sub(RECENT);

    for (i, pull) in ordered.iter().enumerate() {
        let at = pull.row.and_then(|row| corrections.get(&(row, Place::At)));
        stats.pity4 = at.and_then(|c| c.pity4).unwrap_or(stats.pity4 + 1);
        stats.pity5 = at.and_then(|c| c.pity5).unwrap_or(stats.pity5 + 1);
        let (pity4, pity5) = (stats.pity4, stats.pity5);
        let outcome = match at.and_then(|c| c.outcome) {
            Some(outcome) => walk.force(pull, outcome),
            None => walk.step(pull, rate_ups, &rarity).0,
        };

        match pull.rarity {
            5 => {
                stats.count5 += 1;
                pity5_sum += pity5;
                if matches!(outcome, Outcome::Won | Outcome::Lost) {
                    stats.played5 += 1;
                    stats.won5 += usize::from(outcome == Outcome::Won);
                }
                stats.fives.push(Highlight {
                    item_id: pull.item_id,
                    pity: pity5,
                    outcome,
                    time: pull.time,
                    confirmed: pull.id.is_some(),
                    row: pull.row,
                    correction: at.cloned(),
                });
                stats.pity5 = 0;
            }
            4 => {
                stats.count4 += 1;
                stats.pity4 = 0;
            }
            _ => {}
        }

        let after = pull.row.and_then(|row| corrections.get(&(row, Place::After)));
        if let Some(after) = after {
            set_after(&mut stats, &mut walk, after);
        }

        if i >= recent_from {
            stats.recent.push(RecentPull {
                pull: (*pull).clone(),
                pity: if pull.rarity == 4 { pity4 } else { pity5 },
                outcome,
                correction: at.cloned(),
                set_after: after.cloned(),
            });
        }
    }

    (stats.guarantee5, stats.guarantee4) = (walk.guarantee5, walk.guarantee4);
    if stats.count5 > 0 {
        stats.avg_pity5 = Some(pity5_sum as f32 / stats.count5 as f32);
    }
    stats.fives.reverse();
    stats.recent.reverse();
    stats
}

/// Each pull's outcome, in the order of `pulls`, which can hold any pools in any order. An outcome
/// that rests on the standard 5 stars rather than on what's known of the banner, or on the first
/// 50/50 being played, is `Unknown`, for keeping outcomes somewhere they'd be taken as known. The
/// user's corrections are. `complete` says the pulls reach back to the account's first warp
pub fn recorded_outcomes(
    pulls: &[Pull],
    rate_ups: &RateUps,
    corrections: &HashMap<Pool, Corrections>,
    complete: bool,
    rarity: impl Fn(u32) -> Option<u8>,
) -> Vec<Outcome> {
    let none = Corrections::new();
    let mut outcomes = vec![Outcome::None; pulls.len()];
    for pool in Pool::ALL {
        let corrections = corrections.get(&pool).unwrap_or(&none);
        let mut ordered: Vec<usize> = (0..pulls.len()).filter(|&i| pulls[i].pool == pool).collect();
        ordered.sort_by_key(|&i| pulls[i].sort_key());
        let mut walk = Walk::new(pool, complete);
        if let Some(start) = corrections.get(&(POOL_START, Place::After)) {
            walk.set(start);
        }
        for i in ordered {
            let pull = &pulls[i];
            let at = pull.row.and_then(|row| corrections.get(&(row, Place::At)));
            outcomes[i] = match at.and_then(|c| c.outcome) {
                Some(outcome) => walk.force(pull, outcome),
                None => match walk.step(pull, rate_ups, &rarity) {
                    (_, Some(Basis::Guess)) => Outcome::Unknown,
                    (outcome, _) => outcome,
                },
            };
            if let Some(after) = pull.row.and_then(|row| corrections.get(&(row, Place::After))) {
                walk.set(after);
            }
        }
    }
    outcomes
}

/// Sets the counters and guarantees to what a [`Place::After`] correction says
fn set_after(stats: &mut PoolStats, walk: &mut Walk, correction: &Correction) {
    stats.pity5 = correction.pity5.unwrap_or(stats.pity5);
    stats.pity4 = correction.pity4.unwrap_or(stats.pity4);
    walk.set(correction);
}

/// The guarantees through a pool's pulls, taken in the order they were made
struct Walk {
    pool: Pool,
    guarantee5: Option<bool>,
    guarantee4: Option<bool>,
}

impl Walk {
    /// Nothing guaranteed at the start when `not_guaranteed`: from the account's first warp, or
    /// taking the first 50/50 to have been played. Otherwise what came before is unknown, until a
    /// 50/50 tells
    fn new(pool: Pool, not_guaranteed: bool) -> Self {
        let start = (pool.has_rate_up() && not_guaranteed).then_some(false);
        Walk {
            pool,
            guarantee5: start,
            guarantee4: start,
        }
    }

    /// Takes the guarantees a correction gives, where it gives them
    fn set(&mut self, correction: &Correction) {
        if !self.pool.has_rate_up() {
            return;
        }
        self.guarantee5 = correction.guarantee5.or(self.guarantee5);
        self.guarantee4 = correction.guarantee4.or(self.guarantee4);
    }

    /// The next pull, with the outcome the user gave it in place of the one worked out
    fn force(&mut self, pull: &Pull, outcome: Outcome) -> Outcome {
        if !matches!(pull.rarity, 5 | 4) || !self.pool.has_rate_up() {
            return Outcome::None;
        }
        let guarantee = if pull.rarity == 5 {
            &mut self.guarantee5
        } else {
            &mut self.guarantee4
        };
        *guarantee = match outcome {
            Outcome::Lost => Some(true),
            Outcome::Won | Outcome::Guaranteed => Some(false),
            _ => *guarantee,
        };
        outcome
    }

    /// The next pull's outcome, and what told whether it was featured
    fn step(&mut self, pull: &Pull, rate_ups: &RateUps, rarity: impl Fn(u32) -> Option<u8>) -> (Outcome, Option<Basis>) {
        if !matches!(pull.rarity, 5 | 4) || !self.pool.has_rate_up() {
            return (Outcome::None, None);
        }
        let guarantee = if pull.rarity == 5 {
            &mut self.guarantee5
        } else {
            &mut self.guarantee4
        };
        // Not being a standard 5 star doesn't make one featured: a lost 50/50 can give others too.
        // Being one still means it was lost
        let found = featured(pull, rate_ups, rarity).filter(|&(featured, basis)| !(featured && basis == Basis::Guess));
        let featured = found.map(|(featured, _)| featured);
        let outcome = match featured {
            None => Outcome::Unknown,
            Some(false) => Outcome::Lost,
            Some(true) if *guarantee == Some(true) => Outcome::Guaranteed,
            // Without knowing the last one, a featured item may have been guaranteed
            Some(true) if guarantee.is_none() => Outcome::Unknown,
            Some(true) => Outcome::Won,
        };
        *guarantee = match outcome {
            Outcome::Lost => Some(true),
            Outcome::Won | Outcome::Guaranteed => Some(false),
            // A featured item ends any guarantee, whether it was one or not
            Outcome::Unknown if featured == Some(true) => Some(false),
            _ => None,
        };
        (outcome, found.map(|(_, basis)| basis))
    }
}

/// What told whether a pull was featured
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Basis {
    /// What's known of its banner
    Record,
    /// Not being one of the standard 5 stars
    Guess,
}

/// Whether the pull is what its banner featured, if that's known, and what told. `rarity` gives an
/// item's star rating
fn featured(pull: &Pull, rate_ups: &RateUps, rarity: impl Fn(u32) -> Option<u8>) -> Option<(bool, Basis)> {
    if let Some(known) = rate_ups.get(&pull.gacha_id) {
        if known.items.contains(&pull.item_id) {
            return Some((true, Basis::Record));
        }
        if known.not.contains(&pull.item_id) {
            return Some((false, Basis::Record));
        }
        // A list may only have a banner's 5 stars or only its 4 stars, it says nothing about the other
        if known.items.iter().any(|&item| rarity(item) == Some(pull.rarity)) {
            return Some((false, Basis::Record));
        }
    }
    // Without a record, the banner's 5 star is anything but the standard ones. The 50/50 has been
    // lost to more than those for a while, so this only stands in until the capture sees the banner
    match pull.rarity {
        5 => Some((!STANDARD_FIVE_STARS.contains(&pull.item_id), Basis::Guess)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::warps::Sources;

    fn pull(id: i64, gacha_id: u32, item_id: u32, rarity: u8) -> Pull {
        Pull {
            id: Some(id),
            uid: 1,
            pool: Pool::from_gacha_id(gacha_id).unwrap(),
            gacha_id,
            item_id,
            rarity,
            time: crate::warps::from_second(id),
            request_no: None,
            batch_index: 0,
            sources: Sources::API,
            row: None,
        }
    }

    #[test]
    fn a_five_star_resets_only_its_own_counter() {
        let pulls = [
            pull(1, 1001, 20000, 3),
            pull(2, 1001, 1013, 4),
            pull(3, 1001, 20001, 3),
            pull(4, 1001, 1003, 5),
            pull(5, 1001, 20002, 3),
        ];
        let refs: Vec<&Pull> = pulls.iter().collect();
        let stats = pool_stats(Pool::Standard, &refs, &RateUps::new(), &Default::default(), true, |_| None);
        assert_eq!((stats.pity5, stats.pity4), (1, 3));
        assert_eq!(stats.fives[0].pity, 4);
        assert_eq!(stats.fives[0].outcome, Outcome::None);
    }

    #[test]
    fn only_the_departure_warp_runs_out() {
        let finished = |pool: Pool, gacha_id: u32, warps: i64| {
            let pulls: Vec<Pull> = (1..=warps).map(|id| pull(id, gacha_id, 20000, 3)).collect();
            let refs: Vec<&Pull> = pulls.iter().collect();
            pool_stats(pool, &refs, &RateUps::new(), &Default::default(), true, |_| None).finished()
        };
        assert!(!finished(Pool::Departure, 4001, 49));
        assert!(finished(Pool::Departure, 4001, 50));
        assert!(!finished(Pool::Standard, 1001, 90));
    }

    #[test]
    fn losing_a_fifty_fifty_guarantees_the_next() {
        let pulls = [
            pull(1, 2116, 1003, 5), // Himeko on a character banner: lost
            pull(2, 2116, 20000, 3),
            pull(3, 2116, 1506, 5), // featured: guaranteed
            pull(4, 2142, 1506, 5), // featured again: a won 50/50
        ];
        let refs: Vec<&Pull> = pulls.iter().collect();
        let mut rate_ups = RateUps::new();
        for gacha_id in [2116, 2142] {
            rate_ups.insert(gacha_id, Featured {
                items: HashSet::from([1506]),
                not: HashSet::new(),
            });
        }
        let stats = pool_stats(Pool::Character, &refs, &rate_ups, &Default::default(), true, |_| Some(5));
        let outcomes: Vec<Outcome> = stats.fives.iter().rev().map(|h| h.outcome).collect();
        assert_eq!(outcomes, [Outcome::Lost, Outcome::Guaranteed, Outcome::Won]);
        assert_eq!(stats.guarantee5, Some(false));
        assert_eq!((stats.won5, stats.played5), (1, 2));
    }

    #[test]
    fn four_stars_need_to_know_the_banner() {
        let pulls = [pull(1, 2116, 1214, 4), pull(2, 2116, 21002, 4)];
        let refs: Vec<&Pull> = pulls.iter().collect();
        let unknown = pool_stats(Pool::Character, &refs, &RateUps::new(), &Default::default(), true, |_| None);
        assert_eq!(unknown.guarantee4, None);

        let mut rate_ups = RateUps::new();
        rate_ups.insert(2116, Featured {
            items: [1506, 1214, 1109].into_iter().collect(),
            not: HashSet::new(),
        });
        // 1506 is a 5 star, 1214 and 1109 are 4 stars
        let rarity = |item| Some(if item == 1506 { 5 } else { 4 });
        let known = pool_stats(Pool::Character, &refs, &rate_ups, &Default::default(), true, rarity);
        assert_eq!(known.guarantee4, Some(true));
    }

    #[test]
    fn the_first_fifty_fifty_is_taken_as_played() {
        let pulls = [pull(1, 2116, 1506, 5), pull(2, 2116, 1003, 5), pull(3, 2116, 1506, 5)];
        let refs: Vec<&Pull> = pulls.iter().collect();
        let mut rate_ups = RateUps::new();
        rate_ups.insert(2116, Featured {
            items: HashSet::from([1506]),
            not: HashSet::new(),
        });
        let stats = pool_stats(Pool::Character, &refs, &rate_ups, &Default::default(), false, |_| Some(5));
        let outcomes: Vec<Outcome> = stats.fives.iter().rev().map(|h| h.outcome).collect();
        // The first may have come guaranteed, but it's counted a win until the user says otherwise
        assert_eq!(outcomes, [Outcome::Won, Outcome::Lost, Outcome::Guaranteed]);
        assert_eq!(stats.guarantee5, Some(false));
        assert!(stats.starts_unknown);

        // Kept somewhere it'd be taken as known, it stays unknown
        let recorded = recorded_outcomes(&pulls, &rate_ups, &HashMap::new(), false, |_| Some(5));
        assert_eq!(recorded, [Outcome::Unknown, Outcome::Lost, Outcome::Guaranteed]);
    }

    fn kept(mut pull: Pull) -> Pull {
        pull.row = Some(pull.id.unwrap());
        pull
    }

    #[test]
    fn a_pity_set_at_a_pull_counts_on_from_it() {
        // Missing pulls before the second: it came at 75, not 2
        let pulls = [kept(pull(1, 2116, 20000, 3)), kept(pull(2, 2116, 1506, 5)), kept(pull(3, 2116, 20001, 3))];
        let refs: Vec<&Pull> = pulls.iter().collect();
        let corrections = Corrections::from([(
            (2, Place::At),
            Correction {
                pity5: Some(75),
                ..Default::default()
            },
        )]);
        let stats = pool_stats(Pool::Character, &refs, &RateUps::new(), &corrections, true, |_| Some(5));
        assert_eq!(stats.fives[0].pity, 75);
        assert!(stats.fives[0].correction.is_some());
        assert_eq!(stats.pity5, 1);
        assert_eq!(stats.avg_pity5, Some(75.0));
    }

    #[test]
    fn the_current_pity_can_be_set_after_the_latest_pull() {
        let pulls = [kept(pull(1, 2116, 1506, 5)), kept(pull(2, 2116, 20000, 3)), kept(pull(3, 2116, 20001, 3))];
        let refs: Vec<&Pull> = pulls.iter().collect();
        let set = Correction {
            pity5: Some(40),
            pity4: Some(3),
            guarantee5: Some(true),
            ..Default::default()
        };
        let corrections = Corrections::from([((3, Place::After), set.clone())]);
        let stats = pool_stats(Pool::Character, &refs, &RateUps::new(), &corrections, true, |_| Some(5));
        // The 5 star before it keeps its own pity
        assert_eq!(stats.fives[0].pity, 1);
        assert_eq!((stats.pity5, stats.pity4, stats.guarantee5), (40, 3, Some(true)));
        assert_eq!(stats.recent[0].set_after, Some(set));

        // A pull after it counts on from there
        let more = [pulls[0].clone(), pulls[1].clone(), pulls[2].clone(), kept(pull(4, 2116, 20002, 3))];
        let refs: Vec<&Pull> = more.iter().collect();
        let stats = pool_stats(Pool::Character, &refs, &RateUps::new(), &corrections, true, |_| Some(5));
        assert_eq!((stats.pity5, stats.pity4), (41, 4));
    }

    #[test]
    fn a_pity_carried_in_comes_before_the_first_pull() {
        let pulls = [kept(pull(1, 2116, 20000, 3)), kept(pull(2, 2116, 1506, 5))];
        let refs: Vec<&Pull> = pulls.iter().collect();
        let corrections = Corrections::from([(
            (POOL_START, Place::After),
            Correction {
                pity5: Some(60),
                guarantee5: Some(true),
                ..Default::default()
            },
        )]);
        let mut rate_ups = RateUps::new();
        rate_ups.insert(2116, Featured {
            items: HashSet::from([1506]),
            not: HashSet::new(),
        });
        let stats = pool_stats(Pool::Character, &refs, &rate_ups, &corrections, false, |_| Some(5));
        assert_eq!(stats.fives[0].pity, 62);
        assert_eq!(stats.fives[0].outcome, Outcome::Guaranteed);
        assert!(!stats.starts_unknown);
    }

    #[test]
    fn an_outcome_the_user_gives_sets_the_guarantee() {
        let pulls = [kept(pull(1, 2116, 1506, 5)), kept(pull(2, 2116, 1506, 5))];
        let refs: Vec<&Pull> = pulls.iter().collect();
        let mut rate_ups = RateUps::new();
        rate_ups.insert(2116, Featured {
            items: HashSet::from([1506]),
            not: HashSet::new(),
        });
        // The first came guaranteed after a loss before the history; the second was a 50/50 again
        let corrections = Corrections::from([(
            (1, Place::At),
            Correction {
                outcome: Some(Outcome::Guaranteed),
                ..Default::default()
            },
        )]);
        let stats = pool_stats(Pool::Character, &refs, &rate_ups, &corrections, false, |_| Some(5));
        let outcomes: Vec<Outcome> = stats.fives.iter().rev().map(|h| h.outcome).collect();
        assert_eq!(outcomes, [Outcome::Guaranteed, Outcome::Won]);
        assert_eq!((stats.won5, stats.played5), (1, 1));

        let all = HashMap::from([(Pool::Character, corrections)]);
        let recorded = recorded_outcomes(&pulls, &rate_ups, &all, false, |_| Some(5));
        assert_eq!(recorded, [Outcome::Guaranteed, Outcome::Won]);
    }

    #[test]
    fn a_five_star_only_guessed_featured_leaves_the_guarantee_unknown() {
        // No record of the banner: 1506 isn't a standard 5 star, which doesn't make it featured
        let pulls = [pull(1, 2116, 1506, 5)];
        let refs: Vec<&Pull> = pulls.iter().collect();
        let stats = pool_stats(Pool::Character, &refs, &RateUps::new(), &Default::default(), true, |_| None);
        assert_eq!(stats.fives[0].outcome, Outcome::Unknown);
        assert_eq!(stats.guarantee5, None);
    }
}

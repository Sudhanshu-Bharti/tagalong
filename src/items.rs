//! The bag: things found after battles, kept as `name=count` lines in `~/.tagalong/bag`.

use crate::{brain::random, sprite, state};

pub const ORAN: &str = "Oran Berry";
pub const RAZZ: &str = "Razz Berry";
pub const GREAT: &str = "Great Ball";
pub const ULTRA: &str = "Ultra Ball";
pub const CANDY: &str = "Rare Candy";

/// How common each one is.
const ITEMS: [(&str, u32); 15] = [
    (ORAN, 20), (RAZZ, 20), (GREAT, 20), (ULTRA, 8), (CANDY, 8),
    ("Fire Stone", 2), ("Water Stone", 2), ("Thunder Stone", 2), ("Leaf Stone", 2), ("Ice Stone", 2),
    ("Sun Stone", 2), ("Moon Stone", 2), ("Shiny Stone", 2), ("Dusk Stone", 2), ("Dawn Stone", 2),
];

/// One win in this many leaves nothing.
const NOTHING_ODDS: u32 = 3;

/// Everything in the bag, and how many of each.
pub fn all() -> Vec<(&'static str, u32)> {
    parse(&sprite::read("bag"))
}

fn parse(text: &str) -> Vec<(&'static str, u32)> {
    ITEMS.iter()
        .filter_map(|(name, _)| {
            let count = text.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix('=')?.trim().parse().ok())?;
            (count > 0).then_some((*name, count))
        })
        .collect()
}

pub fn count(item: &str) -> u32 {
    all().iter().find(|i| i.0 == item).map_or(0, |i| i.1)
}

pub fn add(item: &'static str) {
    save(item, count(item) + 1);
}

/// False if there is none, or if that could not be saved.
pub fn take(item: &'static str) -> bool {
    let have = count(item);
    have > 0 && save(item, have - 1)
}

fn save(item: &'static str, count: u32) -> bool {
    let mut bag = all();
    bag.retain(|i| i.0 != item);
    bag.push((item, count));
    sprite::write("bag", &bag.iter().map(|(name, n)| format!("{name}={n}\n")).collect::<String>())
}

/// What lies on the ground after a win.
pub fn find(owned: &[String], seed: &mut u32) -> Option<&'static str> {
    if random(seed, 0, NOTHING_ODDS) == 0 {
        return None;
    }
    let mut at = random(seed, 0, ITEMS.iter().map(|i| i.1).sum());
    let found = ITEMS.iter().find(|i| { let here = at < i.1; at = at.saturating_sub(i.1); here })?.0;
    // A stone that nobody can use is no fun.
    let useful: Vec<_> = owned.iter().flat_map(|n| state::stones(n)).filter(|(_, into)| !owned.iter().any(|o| o == into)).collect();
    if found.ends_with(" Stone") && !useful.is_empty() {
        return Some(useful[random(seed, 0, useful.len() as u32) as usize].0);
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bag_survives_a_damaged_file() {
        assert_eq!(parse("Rare Candy=2\nOran Berry= 1\n"), [(ORAN, 1), (CANDY, 2)]);
        assert_eq!(parse("Rare Candy=x\nGreat Ball=0\nMaster Ball=9\n\u{fffd}"), []);
    }

    #[test]
    fn finds_are_varied_and_stones_are_useful() {
        let mut seed = 7;
        let mut finds = |owned: &[String]| (0..2000).map(|_| find(owned, &mut seed)).collect::<Vec<_>>();
        let any = finds(&[]);
        assert!((500..850).contains(&any.iter().filter(|f| f.is_none()).count()));
        assert!(ITEMS.iter().all(|i| any.contains(&Some(i.0))));
        // Growlithe takes only one kind.
        let stones: Vec<_> = finds(&["Growlithe".to_owned()]).into_iter().flatten().filter(|f| f.ends_with("Stone")).collect();
        assert!(!stones.is_empty() && stones.iter().all(|s| *s == "Fire Stone"));
    }

    #[test]
    fn every_stone_exists() {
        assert!(state::STONES.iter().all(|s| ITEMS.iter().any(|i| i.0 == s.1)));
    }
}

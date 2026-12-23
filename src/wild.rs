//! Rules for wild Pokémon: who turns up, how a battle goes, and whether a ball holds. No OS calls.

use crate::{brain::random, pokedex, state};

/// One line per Pokédex number: types, HP, attack, defence, special attack, special defence, speed,
/// catch rate. From PokeAPI.
const SPECIES: &str = include_str!("species.csv");

/// How well each type attacks the others, in the same order: 0 no effect, 5 half, 1 normal, 2 double.
const CHART: [(&str, &str); 18] = [
    ("Normal", "111115105111111111"),
    ("Fighting", "215512502111152125"),
    ("Flying", "121115215112511111"),
    ("Poison", "111555150112111112"),
    ("Ground", "110212512215211111"),
    ("Rock", "152151215211112111"),
    ("Bug", "155511155512121125"),
    ("Ghost", "011111121111121151"),
    ("Steel", "111112115551512112"),
    ("Fire", "111115212552112511"),
    ("Water", "111122111255111511"),
    ("Grass", "115522515525111511"),
    ("Electric", "112101111125511511"),
    ("Psychic", "121211115111151101"),
    ("Ice", "112121115552115211"),
    ("Dragon", "111111115111111210"),
    ("Dark", "151111121111121155"),
    ("Fairy", "121511115511111221"),
];

#[derive(Clone)]
pub struct Species {
    /// Such as "Fire/Flying".
    pub types: &'static str,
    pub stats: [u32; 6],
    /// 3 for legendaries, up to 255 for the most common.
    pub catch_rate: u32,
}

impl Species {
    fn parse(line: &'static str) -> Self {
        let mut parts = line.split(',');
        let types = parts.next().unwrap_or_default();
        let mut number = || parts.next().and_then(|n| n.trim().parse().ok()).unwrap_or_default();
        Species { types, stats: std::array::from_fn(|_| number()), catch_rate: number() }
    }

    /// Types that hurt it more than usual.
    pub fn weaknesses(&self) -> Vec<&'static str> {
        CHART.iter().map(|t| t.0).filter(|t| effect(t, self.types) > 1.0).collect()
    }

    /// How often a ball holds, from 0 to 1.
    pub fn catch_chance(&self) -> f32 {
        0.1 + 0.9 * (self.catch_rate as f32 / 255.0).sqrt()
    }

    pub fn only_at_night(&self) -> bool {
        self.types.split('/').any(|t| t == "Ghost" || t == "Dark")
    }
}

/// By Pokédex number, starting at 1.
pub fn all_species() -> Vec<Species> {
    SPECIES.lines().map(Species::parse).collect()
}

pub fn types() -> impl Iterator<Item = &'static str> {
    CHART.iter().map(|t| t.0)
}

/// `None` for pets that are not Pokémon.
pub fn species(name: &str) -> Option<Species> {
    let (id, _) = pokedex::lookup(name).filter(|p| p.1 == name)?;
    SPECIES.lines().nth(id as usize - 1).map(Species::parse)
}

fn effect(attack: &str, target: &str) -> f32 {
    let Some((_, row)) = CHART.iter().find(|t| t.0 == attack) else { return 1.0 };
    target.split('/').filter_map(|t| CHART.iter().position(|c| c.0 == t)).fold(1.0, |all, i| {
        all * match row.as_bytes()[i] { b'0' => 0.0, b'5' => 0.5, b'2' => 2.0, _ => 1.0 }
    })
}

pub struct Fighter {
    species: Species,
    level: u16,
}

impl Fighter {
    pub fn new(name: &str, level: u16) -> Self {
        // Someone's own creation fights as an average Normal type.
        let species = species(name).unwrap_or(Species { types: "Normal", stats: [70; 6], catch_rate: 0 });
        Fighter { species, level }
    }

    fn stat(&self, i: usize) -> f32 {
        (2 * self.species.stats[i] * self.level as u32) as f32 / 100.0 + 5.0
    }

    /// The share of `other`'s health that one hit takes, by the formula of the games.
    fn hit(&self, other: &Fighter) -> f32 {
        // Its better kind of attack, with the better of its types. Something always gets through.
        let force = (self.stat(1) / other.stat(2)).max(self.stat(3) / other.stat(4));
        let effect = self.species.types.split('/').map(|t| effect(t, other.species.types)).fold(0.25, f32::max);
        // A weak move, so that a battle lasts long enough to watch.
        let damage = ((2.0 * self.level as f32 / 5.0 + 2.0) * 25.0 * force / 50.0 + 2.0) * 1.5 * effect;
        // No battle takes a single hit.
        (damage / (other.stat(0) + other.level as f32 + 5.0)).min(0.5)
    }
}

pub struct Hit {
    pub by_pet: bool,
    /// Health the other one has left, from 1 to 0.
    pub left: f32,
}

/// The whole battle. The last hit leaves the loser at 0.
pub fn battle(pet: &Fighter, wild: &Fighter, seed: &mut u32) -> Vec<Hit> {
    let mut left = [1.0, 1.0];
    let mut hits: Vec<Hit> = Vec::new();
    let mut by_pet = pet.stat(5) >= wild.stat(5);
    while hits.last().is_none_or(|h| h.left > 0.0) {
        let power = if by_pet { pet.hit(wild) } else { wild.hit(pet) };
        let left = &mut left[by_pet as usize];
        *left = (*left - power * random(seed, 85, 101) as f32 / 100.0).max(0.0);
        hits.push(Hit { by_pet, left: *left });
        by_pet = !by_pet;
    }
    hits
}

/// XP for beating it: about a level and a half when both have the same level.
pub fn reward(name: &str, level: u16) -> u32 {
    let total: u32 = Fighter::new(name, level).species.stats.iter().sum();
    level as u32 * 30 * total / 450 + 5
}

/// How many times the ball wobbles, and whether it stays shut.
pub fn throw_ball(name: &str, seed: &mut u32) -> (u32, bool) {
    let chance = species(name).map_or(1.0, |s| s.catch_chance());
    let caught = (random(seed, 0, 1000) as f32) < chance * 1000.0;
    (if caught { 3 } else { random(seed, 1, 4) }, caught)
}

/// One in this many arrivals is the tracked Pokémon.
const TRACK_ODDS: u32 = 2;

/// Who turns up next. `level` is that of the strongest pet, and `owned` ones stay away.
pub fn pick(level: u16, night: bool, tracked: Option<&str>, owned: &[String], seed: &mut u32) -> Option<String> {
    let awake = |s: &Species| night || !s.only_at_night();
    if let Some(name) = tracked
        && random(seed, 0, TRACK_ODDS) == 0
        && species(name).is_some_and(|s| awake(&s))
    {
        return Some(name.to_owned());
    }
    let all: Vec<Species> = SPECIES.lines().map(Species::parse).collect();
    // Legendaries are rare, but not hopeless.
    let weight = |s: &Species| s.catch_rate.max(10);
    let total = all.iter().map(weight).sum();
    // With nearly everything caught, it may take a while until the next one turns up.
    (0..500).find_map(|_| {
        let mut at = random(seed, 0, total);
        let i = all.iter().position(|s| { let here = at < weight(s); at = at.saturating_sub(weight(s)); here })?;
        let (_, name) = pokedex::lookup(&(i + 1).to_string())?;
        // Nobody far too strong to beat.
        (awake(&all[i]) && !owned.contains(&name) && state::evolves_at(&name) <= level + 5).then_some(name)
    })
}

/// The level a wild one has: near the strongest pet's, but never too low for its form.
pub fn level(name: &str, strongest: u16, seed: &mut u32) -> u16 {
    strongest.saturating_sub(random(seed, 0, 6) as u16).max(state::evolves_at(name)).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pokemon_has_its_own_data() {
        assert_eq!(SPECIES.lines().count(), pokedex::search("").len());
        for s in SPECIES.lines().map(Species::parse) {
            assert!(s.types.split('/').all(|t| CHART.iter().any(|c| c.0 == t)));
            assert!(s.stats.iter().all(|n| (1..=255).contains(n)) && (3..=255).contains(&s.catch_rate));
        }
        let s = species("Charizard").unwrap();
        assert_eq!((s.types, s.stats, s.catch_rate), ("Fire/Flying", [78, 84, 78, 109, 85, 100], 45));
        assert_eq!(s.weaknesses(), ["Rock", "Water", "Electric"]);
        assert!(species("My own pet").is_none());
    }

    #[test]
    fn types_work_like_in_the_games() {
        assert_eq!(effect("Water", "Fire"), 2.0);
        assert_eq!(effect("Fire", "Water"), 0.5);
        assert_eq!(effect("Electric", "Water/Flying"), 4.0);
        assert_eq!(effect("Normal", "Ghost"), 0.0);
        assert_eq!(effect("Dragon", "Steel/Fairy"), 0.0);
    }

    fn wins(pet: (&str, u16), wild: (&str, u16)) -> usize {
        let mut seed = 7;
        (0..1000).filter(|_| {
            let hits = battle(&Fighter::new(pet.0, pet.1), &Fighter::new(wild.0, wild.1), &mut seed);
            assert!((2..80).contains(&hits.len()), "{} hits", hits.len());
            hits.last().unwrap().by_pet
        }).count()
    }

    #[test]
    fn type_and_level_decide_battles() {
        assert!(wins(("Squirtle", 10), ("Charmander", 10)) > 900);
        assert!(wins(("Charmander", 10), ("Squirtle", 10)) < 100);
        assert!(wins(("Charmander", 20), ("Squirtle", 5)) > 900);
        // Neither can hurt the other much, but it still ends.
        wins(("Rattata", 1), ("Gastly", 1));
        wins(("My own pet", 100), ("Shuckle", 100));
    }

    #[test]
    fn rare_pokemon_are_harder_to_catch() {
        let mut seed = 7;
        let mut caught = |name| (0..1000).filter(|_| {
            let (wobbles, caught) = throw_ball(name, &mut seed);
            assert!((1..=3).contains(&wobbles) && (!caught || wobbles == 3));
            caught
        }).count();
        let (pidgey, charmander, mewtwo) = (caught("Pidgey"), caught("Charmander"), caught("Mewtwo"));
        assert_eq!(pidgey, 1000);
        assert!((400..560).contains(&charmander) && (140..260).contains(&mewtwo), "{charmander} {mewtwo}");
    }

    #[test]
    fn the_right_pokemon_turn_up() {
        let mut seed = 7;
        let owned = ["Pidgey".to_owned()];
        let mut seen = |level, night, tracked| -> Vec<String> {
            (0..300).map(|_| pick(level, night, tracked, &owned, &mut seed).unwrap()).collect()
        };
        let day = seen(5, false, Some("Pikachu"));
        assert!((110..190).contains(&day.iter().filter(|n| *n == "Pikachu").count()));
        assert!(!day.iter().any(|n| species(n).unwrap().only_at_night() || n == "Pidgey" || n == "Charizard"));
        assert!(seen(5, true, None).iter().any(|n| species(n).unwrap().only_at_night()));
        assert!(!seen(5, false, Some("Gastly")).iter().any(|n| n == "Gastly"));
        assert!(seen(50, false, None).iter().any(|n| state::evolves_at(n) > 30));
    }

    #[test]
    fn wild_levels_suit_the_party_and_the_form() {
        let mut seed = 7;
        for _ in 0..100 {
            assert!((15..=20).contains(&level("Pidgey", 20, &mut seed)));
            assert_eq!(level("Charizard", 20, &mut seed), 36);
            assert_eq!(level("Pidgey", 1, &mut seed), 1);
        }
    }

    #[test]
    fn a_win_is_worth_about_a_level_and_a_half() {
        for at in [5u16, 20, 50] {
            let need = (2 * at as u32 - 1) * 10;
            let levels = reward("Ivysaur", at) as f32 / need as f32;
            assert!((1.0..2.0).contains(&levels), "{levels} at {at}");
        }
    }
}

//! Rules for wild Pokémon: who turns up, how a battle goes, and whether a ball holds. No OS calls.

use crate::{brain::random, items, pokedex, sprite, state};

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
    let name = if name == sprite::CLASSIC { "Pikachu" } else { name };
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

    /// The type it attacks with: the better one of its own, and how well that works.
    fn best_type(&self, other: &Fighter) -> (&'static str, f32) {
        let all = self.species.types.split('/').map(|t| (t, effect(t, other.species.types)));
        all.max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or(("Normal", 1.0))
    }

    /// The share of `other`'s health that one hit takes, by the formula of the games.
    fn hit(&self, other: &Fighter) -> f32 {
        // Its better kind of attack, with the better of its types. Something always gets through.
        let force = (self.stat(1) / other.stat(2)).max(self.stat(3) / other.stat(4));
        let effect = self.best_type(other).1.max(0.25);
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
    /// The type of the attack.
    pub kind: &'static str,
}

/// The whole battle. The last hit leaves the loser at 0.
/// `left` is the health of both at the start: the pet's, then the wild one's.
pub fn battle(pet: &Fighter, wild: &Fighter, mut left: [f32; 2], seed: &mut u32) -> Vec<Hit> {
    let mut hits: Vec<Hit> = Vec::new();
    let mut by_pet = pet.stat(5) >= wild.stat(5);
    while hits.last().is_none_or(|h| h.left > 0.0) {
        let power = if by_pet { pet.hit(wild) } else { wild.hit(pet) };
        let left = &mut left[by_pet as usize];
        *left = (*left - power * random(seed, 85, 101) as f32 / 100.0).max(0.0);
        let kind = if by_pet { pet.best_type(wild) } else { wild.best_type(pet) }.0;
        hits.push(Hit { by_pet, left: *left, kind });
        by_pet = !by_pet;
    }
    hits
}

/// XP for beating it: about a level and a half when both have the same level.
pub fn reward(name: &str, level: u16) -> u32 {
    let total: u32 = Fighter::new(name, level).species.stats.iter().sum();
    level as u32 * 30 * total / 450 + 5
}

/// How often this ball holds, from 0 to 1. `calm` is after a Razz Berry.
pub fn chance(name: &str, ball: Option<&str>, calm: bool) -> f32 {
    let help = match ball { Some(items::GREAT) => 1.5, Some(items::ULTRA) => 2.0, _ => 1.0 };
    (species(name).map_or(1.0, |s| s.catch_chance()) * help * if calm { 1.5 } else { 1.0 }).min(1.0)
}

/// How many times the ball wobbles, and whether it stays shut.
pub fn throw_ball(chance: f32, seed: &mut u32) -> (u32, bool) {
    let caught = (random(seed, 0, 1000) as f32) < chance * 1000.0;
    (if caught { 3 } else { random(seed, 1, 4) }, caught)
}

/// Something special about a day. The same for everyone, so it needs no server.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Event {
    /// A legendary Pokémon is around until it is beaten.
    Legend,
    /// A weekend with more of one type.
    Type(&'static str),
}

/// `day` counts from 1 January 1970, a Thursday.
pub fn event(day: u32) -> Option<Event> {
    let (week, weekday) = ((day + 3) / 7, (day + 3) % 7);
    let mut seed = (week + 1).wrapping_mul(0x9e37_79b1) | 1;
    if weekday >= 5 {
        // Those that sleep during the day would make for half a weekend.
        let kinds: Vec<_> = types().filter(|t| !["Ghost", "Dark"].contains(t)).collect();
        return Some(Event::Type(kinds[random(&mut seed, 0, kinds.len() as u32) as usize]));
    }
    (weekday == random(&mut seed, 0, 5)).then_some(Event::Legend)
}

/// Days since 1 January 1970.
pub fn day(year: u32, month: u32, day: u32) -> u32 {
    // Years that begin in March have their leap day last.
    let (y, m) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    y * 365 + y / 4 - y / 100 + y / 400 + (m * 153 + 2) / 5 + day - 1 - 719_468
}

impl Event {
    pub fn news(self) -> String {
        match self {
            Event::Legend => "A legendary Pok\u{e9}mon is around today.".to_owned(),
            Event::Type(kind) => format!("This weekend, more {kind} types turn up."),
        }
    }
}

/// Legendary, mythical, or just as rare and strong.
pub fn is_legend(name: &str) -> bool {
    species(name).is_some_and(|s| s.catch_rate <= 45 && s.stats.iter().sum::<u32>() >= 570)
        && state::evolution(name).is_none() && state::evolves_at(name) == 0
}

/// One in this many arrivals is the tracked Pokémon, and one of the others fits the day's event.
const TRACK_ODDS: u32 = 2;

/// Who turns up next. `level` is that of the strongest pet, and `owned` ones stay away.
pub fn pick(level: u16, night: bool, tracked: Option<&str>, event: Option<Event>, owned: &[String], seed: &mut u32) -> Option<String> {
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
    let event = event.filter(|_| random(seed, 0, TRACK_ODDS) == 0);
    let fits = |name: &str, s: &Species| match event {
        Some(Event::Legend) => is_legend(name),
        Some(Event::Type(kind)) => s.types.split('/').any(|t| t == kind),
        None => true,
    };
    // With nearly everything caught, it may take a while until the next one turns up.
    (0..500).find_map(|n| {
        let mut at = random(seed, 0, total);
        let i = all.iter().position(|s| { let here = at < weight(s); at = at.saturating_sub(weight(s)); here })?;
        let (_, name) = pokedex::lookup(&(i + 1).to_string())?;
        // Nobody far too strong to beat.
        // Everyone who fits the event may be caught already. Then anyone will do.
        (awake(&all[i]) && (n >= 400 || fits(&name, &all[i])) && !owned.contains(&name) && state::evolves_at(&name) <= level + 5).then_some(name)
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
        assert_eq!(species(sprite::CLASSIC).unwrap().types, "Electric");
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
            let hits = battle(&Fighter::new(pet.0, pet.1), &Fighter::new(wild.0, wild.1), [1.0; 2], &mut seed);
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
            let (wobbles, caught) = throw_ball(chance(name, None, false), &mut seed);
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
            (0..300).map(|_| pick(level, night, tracked, None, &owned, &mut seed).unwrap()).collect()
        };
        let day = seen(5, false, Some("Pikachu"));
        assert!((110..190).contains(&day.iter().filter(|n| *n == "Pikachu").count()));
        assert!(!day.iter().any(|n| species(n).unwrap().only_at_night() || n == "Pidgey" || n == "Charizard"));
        assert!(seen(5, true, None).iter().any(|n| species(n).unwrap().only_at_night()));
        assert!(!seen(5, false, Some("Gastly")).iter().any(|n| n == "Gastly"));
        assert!(seen(50, false, None).iter().any(|n| state::evolves_at(n) > 30));
    }

    #[test]
    fn a_berry_gives_a_second_chance_and_good_balls_hold_better() {
        let mut seed = 7;
        let hits = battle(&Fighter::new("Charmander", 10), &Fighter::new("Squirtle", 10), [1.0, 0.01], &mut seed);
        assert!(hits.last().unwrap().by_pet && hits.len() <= 2);
        assert_eq!(hits.last().unwrap().kind, "Fire");
        let hits = battle(&Fighter::new("Charizard", 40), &Fighter::new("Bulbasaur", 10), [1.0; 2], &mut seed);
        assert!(["Fire", "Flying"].contains(&hits[0].kind));
        let mewtwo = |ball, calm| (chance("Mewtwo", ball, calm) * 100.0) as u32;
        assert_eq!([mewtwo(None, false), mewtwo(Some(items::GREAT), false), mewtwo(Some(items::ULTRA), true)], [19, 29, 59]);
        assert_eq!(chance("Pidgey", Some(items::ULTRA), true), 1.0);
    }

    #[test]
    fn events_come_every_week() {
        assert_eq!((day(1970, 1, 1), day(2000, 2, 29), day(2026, 12, 24)), (0, 11_016, 20_811));
        let start = day(2026, 12, 21); // A Monday.
        let mut kinds = std::collections::HashSet::new();
        for week in 0..100 {
            let days: Vec<_> = (0..7).map(|d| event(start + week * 7 + d)).collect();
            assert_eq!(days[..5].iter().filter(|e| **e == Some(Event::Legend)).count(), 1);
            assert!(days[..5].iter().all(|e| !matches!(e, Some(Event::Type(_)))));
            let Some(Event::Type(kind)) = days[5] else { panic!("a weekend without a type") };
            assert_eq!(days[5], days[6]);
            kinds.insert(kind);
        }
        assert_eq!(kinds.len(), 16);
    }

    #[test]
    fn events_bring_the_right_pokemon() {
        assert!(["Mewtwo", "Mew", "Rayquaza"].iter().all(|n| is_legend(n)));
        assert!(!["Dragonite", "Metagross", "Arcanine", "Eevee", "My own pet"].iter().any(|n| is_legend(n)));
        let mut seed = 7;
        let mut seen = |event| (0..60).map(|_| pick(50, false, None, Some(event), &[], &mut seed).unwrap()).collect::<Vec<_>>();
        assert!((15..50).contains(&seen(Event::Legend).iter().filter(|n| is_legend(n)).count()));
        let fire = seen(Event::Type("Fire")).iter().filter(|n| species(n).unwrap().types.contains("Fire")).count();
        assert!((20..50).contains(&fire), "{fire}");
        let legends: Vec<_> = pokedex::search("").into_iter().map(|p| p.1).filter(|n| is_legend(n)).collect();
        assert!((0..60).all(|_| pick(50, false, None, Some(Event::Legend), &legends, &mut seed).is_some()));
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

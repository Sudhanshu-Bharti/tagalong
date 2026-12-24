//! What the pet is doing and where. No OS calls, so every platform behaves the same.

use crate::{sprite::Pet, state};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pose {
    WalkLeft,
    WalkRight,
    Idle,
    Sleep,
    Emote,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    None,
    LevelUp(u16),
    Evolve { level: u16, into: &'static str },
}

/// Longest nap between ticks; the platform uses each tick to notice full-screen apps.
const MAX_WAIT: u32 = 1000;

/// Walking speed in art pixels per second.
const WALK: f32 = 15.0;

/// Speed when it has a goal.
const RUN: f32 = 90.0;

/// Tricks that have their own moment, so they are never picked at random.
const SPECIAL: &[&str] = &["Hurt", "Faint", "Wake", "HitGround", "Cringe"];
/// Everyday things. A pet that can do them does them more often than fighting moves.
const EVERYDAY: &[&str] = &["Eat", "Sit", "LookUp", "Nod", "DeepBreath", "Pose", "Appeal", "Dance", "Sing"];
/// To celebrate with, the best first.
const HAPPY: &[&str] = &["Appeal", "Dance", "Pose", "Rotate", "Hop"];

/// xorshift32: good enough to look unplanned. The seed must not be 0.
pub fn random(seed: &mut u32, lo: u32, hi: u32) -> u32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    lo + *seed % (hi - lo)
}

pub struct Brain {
    pub x: f32,
    /// Where the feet are.
    pub y: f32,
    vy: f32,
    pub pose: Pose,
    pose_left: u32,
    anim_ms: u32,
    /// Screen pixels per art pixel, so speeds look the same on every display.
    pub scale: f32,
    seed: u32,
    emote_idx: usize,
    /// The name and length of each emote.
    tricks: Vec<(&'static str, u32)>,
    /// Which of `Pet::looks` it shows while standing, counted from 1, or 0 to face the viewer.
    pub look: usize,
    pub xp: u32,
    xp_timer: u32,
    /// Until it can greet another pet again.
    meet_left: u32,
    /// Where `x` should get to, running. Cleared on arrival.
    pub goal: Option<f32>,
    name: String,
}

impl Brain {
    pub fn new(name: &str, seed: u32, scale: f32, width: f32, floor: f32, tricks: &[(&'static str, u32)]) -> Self {
        let xp = state::load_xp(name);
        let mut b = Brain {
            x: 0.0, y: floor, vy: 0.0, pose: Pose::Idle, pose_left: 2000, anim_ms: 0,
            scale, seed: seed | 1, emote_idx: 0, tricks: tricks.to_vec(), look: 0, xp, xp_timer: 0, meet_left: 5000, goal: None,
            name: name.to_owned(),
        };
        b.x = b.rand(0, width.max(1.0) as u32) as f32;
        b
    }

    pub fn set_name(&mut self, name: &str) {
        state::save_xp(&self.name, self.xp);
        self.name = name.to_owned();
        self.xp = state::load_xp(name);
        self.xp_timer = 0;
    }

    /// Award XP and check for level-up / evolution.
    pub fn gain_xp(&mut self, amount: u32) -> Event {
        let old_level = state::level(self.xp);
        self.xp += amount;
        let new_level = state::level(self.xp);
        if new_level > old_level {
            // Past the level counts too, so a failed download is retried at the next level.
            return match state::evolution(&self.name) {
                Some((into, at)) if new_level >= at => Event::Evolve { level: new_level, into },
                _ => Event::LevelUp(new_level),
            };
        }
        Event::None
    }

    pub fn save(&self) {
        state::save_xp(&self.name, self.xp);
    }

    /// Advance by `dt` ms. `width` is how far right `x` may go.
    pub fn step(&mut self, dt: u32, width: f32, floor: f32) -> Event {
        self.anim_ms = self.anim_ms.wrapping_add(dt);
        self.pose_left = self.pose_left.saturating_sub(dt);
        if self.pose_left == 0 {
            self.next_pose();
        }
        self.meet_left = self.meet_left.saturating_sub(dt);
        // +1 XP every 10 seconds, not counting time the computer was asleep.
        self.xp_timer += dt.min(MAX_WAIT);
        let event = if self.xp_timer >= 10_000 {
            self.xp_timer -= 10_000;
            self.gain_xp(1)
        } else {
            Event::None
        };

        // After a long wait, move as if one normal tick passed instead of teleporting.
        let s = dt.min(100) as f32 / 1000.0;
        let walk = WALK * self.scale * s;
        if let Some(goal) = self.goal.map(|g| g.clamp(0.0, width.max(0.0))) {
            let run = RUN * self.scale * s;
            let pose = if goal < self.x { Pose::WalkLeft } else { Pose::WalkRight };
            if self.pose != pose {
                self.set(pose, 1000);
            }
            self.pose_left = 1000;
            if (goal - self.x).abs() <= run {
                (self.x, self.goal) = (goal, None);
                self.set(Pose::Idle, 1000);
            } else {
                self.x += run.copysign(goal - self.x);
            }
        }
        match self.pose {
            _ if self.goal.is_some() => {}
            Pose::WalkLeft => self.x -= walk,
            Pose::WalkRight => self.x += walk,
            _ => {}
        }
        if self.x <= 0.0 && self.pose == Pose::WalkLeft {
            self.pose = Pose::WalkRight;
        } else if self.x >= width && self.pose == Pose::WalkRight {
            self.pose = Pose::WalkLeft;
        }
        self.x = self.x.clamp(0.0, width.max(0.0));

        if self.y > floor {
            // The taskbar slid up under the pet and lifts it.
            self.y = (self.y - 400.0 * self.scale * s).max(floor);
            self.vy = 0.0;
        } else if self.airborne(floor) {
            self.vy += 500.0 * self.scale * s;
            self.y += self.vy * s;
            if self.y >= floor {
                // Dropped from high up, not just hopping.
                let hard = self.vy > 200.0 * self.scale;
                (self.y, self.vy) = (floor, 0.0);
                if hard {
                    self.act("HitGround");
                }
            }
        }
        event
    }

    /// Play one emote for a while.
    pub fn play(&mut self, emote: usize, ms: u32) {
        self.emote_idx = emote;
        self.set(Pose::Emote, ms);
    }

    /// Do this trick for as long as it takes. False if it has no art for it.
    pub fn act(&mut self, trick: &str) -> bool {
        let Some(i) = self.tricks.iter().position(|t| t.0 == trick) else { return false };
        let (_, once) = self.tricks[i];
        let ms = match trick {
            "Sit" => self.rand(8_000, 25_000),
            "LookUp" => self.rand(3_000, 6_000),
            "Pose" => 1_800,
            "Cringe" => 800,
            "Wake" | "HitGround" | "DeepBreath" => once,
            // Always to the end, so that no trick stops halfway.
            _ => (self.rand(1_500, 3_500) / once.max(1)).max(1) * once,
        };
        self.play(i, ms);
        true
    }

    /// The trick it is doing now.
    pub fn trick(&self) -> Option<&'static str> {
        self.tricks.get(self.emote_idx).filter(|_| self.pose == Pose::Emote).map(|t| t.0)
    }

    /// Jump for joy.
    pub fn celebrate(&mut self) {
        self.cheer();
        let _ = HAPPY.iter().any(|t| self.act(t));
    }

    /// Clicked: cheer and earn XP. On Windows, battles give the XP instead.
    #[cfg(not(windows))]
    pub fn poke(&mut self) -> Event {
        self.cheer();
        self.gain_xp(10)
    }

    /// Hop, and do the next trick. Asleep, it gets a fright instead.
    pub fn cheer(&mut self) {
        let next = (1..=self.tricks.len()).map(|i| (self.emote_idx + i) % self.tricks.len()).find(|i| !SPECIAL.contains(&self.tricks[*i].0));
        let startled = self.pose == Pose::Sleep && self.act("Cringe");
        if !startled && !next.is_some_and(|i| self.act(self.tricks[i].0)) {
            self.set(Pose::Idle, 2500);
        }
        if self.vy == 0.0 {
            self.vy = -90.0 * self.scale;
        }
    }

    /// Two pets that bump into each other cheer, then leave each other alone for a while.
    pub fn greet(&mut self, other: &mut Brain, gap: f32) -> bool {
        let free = |b: &Brain| b.meet_left == 0 && b.vy == 0.0 && !matches!(b.pose, Pose::Sleep | Pose::Emote);
        let met = gap.abs() < 24.0 * self.scale && free(self) && free(other);
        if met {
            for b in [self, other] {
                if !b.act("Nod") {
                    b.cheer();
                }
                b.meet_left = 60_000;
            }
        }
        met
    }

    /// Dangling from the mouse, legs kicking. Letting go above the floor makes it fall.
    pub fn carry(&mut self, dt: u32, x: f32, y: f32) {
        if self.pose != Pose::WalkRight {
            self.set(Pose::WalkRight, 0);
        }
        self.anim_ms = self.anim_ms.wrapping_add(dt);
        (self.x, self.y, self.vy, self.pose_left) = (x, y, 0.0, 500);
    }

    /// Being looked at: stop walking, but let a sleeping pet sleep and an emote finish.
    pub fn stay(&mut self) {
        match self.pose {
            Pose::WalkLeft | Pose::WalkRight => self.set(Pose::Idle, 1000),
            Pose::Idle | Pose::Sleep => self.pose_left = self.pose_left.max(1000),
            Pose::Emote => {}
        }
    }

    fn anim<'a>(&self, pet: &'a Pet) -> &'a crate::sprite::Anim {
        if self.pose == Pose::Emote && !pet.emotes.is_empty() {
            &pet.emotes[self.emote_idx % pet.emotes.len()]
        } else {
            let i = if self.pose == Pose::Emote { Pose::Idle as usize } else { self.pose as usize };
            let turned = self.look.checked_sub(1).filter(|_| i == Pose::Idle as usize).and_then(|l| pet.looks.get(l));
            turned.unwrap_or(&pet.anims[i])
        }
    }

    pub fn frame(&self, pet: &Pet) -> usize {
        self.anim(pet).at(self.anim_ms).0
    }

    /// Different for every animation it can show.
    pub fn shows(&self) -> (Pose, usize) {
        (self.pose, match self.pose { Pose::Emote => self.emote_idx, Pose::Idle => self.look, _ => 0 })
    }

    pub fn set_tricks(&mut self, tricks: &[(&'static str, u32)]) {
        self.tricks = tricks.to_vec();
        // The same number may stand for something else now.
        if self.pose == Pose::Emote {
            self.set(Pose::Idle, 2000);
        }
    }

    /// As big as on screen.
    pub fn frame_pixels(&self, pet: &Pet) -> Vec<u32> {
        let a = self.anim(pet);
        a.frames[a.at(self.anim_ms).0].0.enlarged(pet.scale).px
    }

    /// How long the platform can sleep before anything visible changes.
    pub fn wait(&self, pet: &Pet, floor: f32) -> u32 {
        if self.y != floor || self.airborne(floor) {
            return 16;
        }
        if self.goal.is_some() {
            return 33;
        }
        match self.pose {
            // Until it reaches the next art pixel; waking any sooner would show nothing new.
            Pose::WalkLeft | Pose::WalkRight => {
                let at = (self.x / self.scale).fract();
                let left = if self.pose == Pose::WalkRight { 1.0 - at } else { at };
                ((left / WALK * 1000.0) as u32 + 1).max(16)
            }
            _ => self.anim(pet).at(self.anim_ms).1.min(self.pose_left).clamp(16, MAX_WAIT),
        }
    }

    fn airborne(&self, floor: f32) -> bool {
        self.y < floor || self.vy != 0.0
    }

    fn next_pose(&mut self) {
        let roll = self.rand(0, 12);
        let acts = match (self.pose, self.trick()) {
            (Pose::Sleep, _) => self.act("Wake"),
            // A good stretch.
            (_, Some("Wake")) => self.act("DeepBreath"),
            // It stumbles, but only this way: there is no art for the other one.
            (Pose::WalkRight, _) if roll == 0 => self.act("HitGround"),
            (Pose::Idle, _) if (2..5).contains(&roll) => self.any_trick(),
            _ => false,
        };
        if acts {
            return;
        }
        let (pose, ms) = match (self.pose, roll) {
            (Pose::Idle, 0 | 1) => (Pose::Sleep, self.rand(20_000, 60_000)),
            (Pose::Idle, n) => (if n % 2 == 0 { Pose::WalkLeft } else { Pose::WalkRight }, self.rand(4_000, 14_000)),
            _ => (Pose::Idle, self.rand(4_000, 12_000)),
        };
        self.set(pose, ms);
    }

    fn any_trick(&mut self) -> bool {
        let can = |only: &[&str]| -> Vec<&'static str> {
            self.tricks.iter().map(|t| t.0).filter(|t| !SPECIAL.contains(t) && (only.is_empty() || only.contains(t))).collect()
        };
        let (everyday, all) = (can(EVERYDAY), can(&[]));
        let from = if !everyday.is_empty() && self.rand(0, 3) > 0 { everyday } else { all };
        let pick = self.rand(0, from.len().max(1) as u32) as usize;
        from.get(pick).is_some_and(|t| self.act(t))
    }

    fn set(&mut self, pose: Pose, ms: u32) {
        (self.pose, self.pose_left, self.anim_ms) = (pose, ms, 0);
    }

    fn rand(&mut self, lo: u32, hi: u32) -> u32 {
        random(&mut self.seed, lo, hi)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOP: &[(&str, u32)] = &[("Hop", 400)];

    #[test]
    fn an_hour_of_roaming_stays_on_screen_and_uses_every_pose() {
        let pet = crate::sprite::test_pet();
        let mut b = Brain::new("test", 42, 2.0, 800.0, 1000.0, &pet.tricks);
        let (mut ms, mut ticks) = (0, 0);
        let (mut seen_core, mut seen_emote) = ([false; 4], false);
        while ms < 3_600_000 {
            let wait = b.wait(&pet, 1000.0);
            assert!((16..=MAX_WAIT).contains(&wait));
            let _ = b.step(wait, 800.0, 1000.0);
            assert!((0.0..=800.0).contains(&b.x) && b.y == 1000.0);
            if b.pose == Pose::Emote { seen_emote = true; } else { seen_core[b.pose as usize] = true; }
            ms += wait;
            ticks += 1;
        }
        assert_eq!(seen_core, [true; 4]);
        assert!(seen_emote, "emote was never used");
        assert!(ticks < 3600 * 10, "too many wake-ups: {ticks}");
    }

    #[test]
    fn walks_at_the_same_speed_however_long_the_waits_are() {
        let pet = crate::sprite::test_pet();
        for scale in [2.0, 3.0] {
            let mut b = Brain::new("test", 42, scale, 8000.0, 1000.0, &[]);
            b.set(Pose::WalkRight, 60_000);
            b.x = 0.0;
            let (mut ms, mut ticks) = (0, 0);
            while ms < 10_000 {
                let wait = b.wait(&pet, 1000.0);
                b.step(wait, 8000.0, 1000.0);
                (ms, ticks) = (ms + wait, ticks + 1);
            }
            assert!((b.x / scale - 150.0).abs() < 2.0, "{}", b.x);
            assert!(ticks <= 160, "{ticks}");
        }
    }

    #[test]
    fn runs_to_a_goal_and_stops_there() {
        let mut b = Brain::new("test", 42, 2.0, 800.0, 1000.0, HOP);
        for (from, goal, end) in [(0.0, 500.0, 500.0), (700.0, -50.0, 0.0), (300.0, 300.0, 300.0)] {
            (b.x, b.goal) = (from, Some(goal));
            let ms = (0..).step_by(33).find(|_| { b.step(33, 800.0, 1000.0); b.goal.is_none() }).unwrap();
            assert_eq!((b.x, b.pose), (end, Pose::Idle));
            assert!(ms < 5000);
        }
    }

    #[test]
    fn stays_put_while_looked_at() {
        let mut b = Brain::new("test", 42, 2.0, 800.0, 1000.0, HOP);
        b.set(Pose::WalkRight, 9000);
        b.stay();
        let x = b.x;
        for _ in 0..1000 {
            b.stay();
            b.step(100, 800.0, 1000.0);
        }
        assert_eq!((b.x, b.pose), (x, Pose::Idle));
    }

    #[test]
    fn pets_greet_once_when_they_meet() {
        let new = || Brain::new("test", 7, 2.0, 800.0, 1000.0, HOP);
        let (mut a, mut b) = (new(), new());
        assert!(!a.greet(&mut b, 0.0), "too soon after appearing");
        (a.meet_left, b.meet_left) = (0, 0);
        assert!(!a.greet(&mut b, 100.0), "too far apart");
        assert!(a.greet(&mut b, -10.0));
        assert_eq!((a.pose, b.pose), (Pose::Emote, Pose::Emote));
        assert!(!a.greet(&mut b, 0.0));
    }

    /// Everything a well-drawn pet can do.
    const ALL: &[(&str, u32)] = &[
        ("Attack", 500), ("Hurt", 200), ("Faint", 500), ("Eat", 466), ("Sit", 60_400), ("DeepBreath", 1033),
        ("Wake", 700), ("HitGround", 566), ("Cringe", 166),
    ];

    #[test]
    fn everything_happens_at_the_right_moment() {
        let mut b = Brain::new("test", 42, 2.0, 8000.0, 1000.0, ALL);
        let (mut last, mut seen) = ((Pose::Idle, None), std::collections::HashSet::new());
        for _ in 0..200_000 {
            b.step(100, 8000.0, 1000.0);
            let now = (b.pose, b.trick());
            if now != last {
                match (last, now.1) {
                    ((from, _), Some("Wake")) => assert_eq!(from, Pose::Sleep),
                    ((from, _), Some("HitGround")) => assert_eq!(from, Pose::WalkRight),
                    ((_, before), Some("DeepBreath")) => assert!(before == Some("Wake") || last.0 == Pose::Idle),
                    _ => {}
                }
                assert!(last.0 != Pose::Sleep || now.1 == Some("Wake"));
                seen.extend(now.1);
                last = now;
            }
        }
        // It never gets hurt or faints for no reason, and nobody woke it.
        let mut seen: Vec<_> = seen.into_iter().collect();
        seen.sort();
        assert_eq!(seen, ["Attack", "DeepBreath", "Eat", "HitGround", "Sit", "Wake"]);
    }

    #[test]
    fn a_fright_a_fall_and_a_party() {
        let mut b = Brain::new("test", 7, 2.0, 800.0, 1000.0, ALL);
        b.set(Pose::Sleep, 9000);
        b.cheer();
        assert_eq!(b.trick(), Some("Cringe"));
        for (from, trick) in [(300.0, Some("HitGround")), (980.0, None)] {
            b.set(Pose::Idle, 60_000);
            (b.y, b.vy) = (from, 0.0);
            while b.y < 1000.0 {
                b.step(16, 800.0, 1000.0);
            }
            assert_eq!(b.trick(), trick);
        }
        for tricks in [&[("Hop", 400), ("Pose", 300)][..], HOP] {
            let mut b = Brain::new("test", 7, 2.0, 800.0, 1000.0, tricks);
            b.celebrate();
            assert_eq!(b.trick(), tricks.last().map(|t| t.0));
        }
    }

    #[test]
    fn falls_back_to_the_floor_when_dropped() {
        let mut b = Brain::new("test", 7, 2.0, 800.0, 1000.0, &[]);
        b.carry(16, 300.0, 200.0);
        assert_eq!((b.x, b.y), (300.0, 200.0));
        for _ in 0..300 {
            b.step(16, 800.0, 1000.0);
        }
        assert_eq!((b.y, b.vy), (1000.0, 0.0));
    }

    #[test]
    fn evolves_at_or_after_the_level() {
        let mut b = Brain::new("Charmander", 1, 2.0, 800.0, 1000.0, &[]);
        b.xp = 15 * 15 * 10 - 1;
        assert_eq!(b.gain_xp(1), Event::Evolve { level: 16, into: "Charmeleon" });
        assert_eq!(b.gain_xp(1), Event::None);
        b.xp = 16 * 16 * 10 - 1;
        assert_eq!(b.gain_xp(1), Event::Evolve { level: 17, into: "Charmeleon" });
    }

    #[test]
    fn follows_the_taskbar_and_lands_after_a_hop() {
        let mut b = Brain::new("test", 1, 2.0, 800.0, 1078.0, &[]);
        let settle = |b: &mut Brain, floor: f32| (0..200).for_each(|_| { let _ = b.step(16, 800.0, floor); });
        settle(&mut b, 1020.0);
        assert_eq!(b.y, 1020.0);
        settle(&mut b, 1078.0);
        assert_eq!(b.y, 1078.0);
        b.cheer();
        let _ = b.step(16, 800.0, 1078.0);
        assert!(b.y < 1078.0);
        settle(&mut b, 1078.0);
        assert_eq!((b.y, b.vy), (1078.0, 0.0));
    }
}

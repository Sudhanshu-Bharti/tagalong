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
    n_emotes: usize,
    pub xp: u32,
    xp_timer: u32,
    /// Until it can greet another pet again.
    meet_left: u32,
    /// Where `x` should get to, running. Cleared on arrival.
    pub goal: Option<f32>,
    name: String,
}

impl Brain {
    pub fn new(name: &str, seed: u32, scale: f32, width: f32, floor: f32, n_emotes: usize) -> Self {
        let xp = state::load_xp(name);
        let mut b = Brain {
            x: 0.0, y: floor, vy: 0.0, pose: Pose::Idle, pose_left: 2000, anim_ms: 0,
            scale, seed: seed | 1, emote_idx: 0, n_emotes, xp, xp_timer: 0, meet_left: 5000, goal: None,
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
                (self.y, self.vy) = (floor, 0.0);
            }
        }
        event
    }

    /// Play one emote for a while.
    pub fn play(&mut self, emote: usize, ms: u32) {
        self.emote_idx = emote;
        self.set(Pose::Emote, ms);
    }

    /// Clicked: cheer and earn XP. On Windows, battles give the XP instead.
    #[cfg(not(windows))]
    pub fn poke(&mut self) -> Event {
        self.cheer();
        self.gain_xp(10)
    }

    /// Wake up, hop, and play the next emote.
    pub fn cheer(&mut self) {
        if self.n_emotes > 0 {
            self.emote_idx = (self.emote_idx + 1) % self.n_emotes;
            self.set(Pose::Emote, 1500);
        } else {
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
                b.cheer();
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
            &pet.anims[i]
        }
    }

    pub fn frame(&self, pet: &Pet) -> usize {
        self.anim(pet).at(self.anim_ms).0
    }

    pub fn emote_idx(&self) -> usize { self.emote_idx }

    pub fn set_emotes(&mut self, n: usize) {
        self.n_emotes = n;
        if self.pose == Pose::Emote && n == 0 {
            self.set(Pose::Idle, 2000);
        }
    }

    pub fn frame_pixels<'a>(&self, pet: &'a Pet) -> &'a [u32] {
        let a = self.anim(pet);
        &a.frames[a.at(self.anim_ms).0].0.px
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
        let (pose, ms) = match (self.pose, self.rand(0, 10)) {
            (Pose::Idle, 0 | 1) => (Pose::Sleep, self.rand(20_000, 60_000)),
            (Pose::Idle, 2 | 3) if self.n_emotes > 0 => {
                self.emote_idx = self.rand(0, self.n_emotes as u32) as usize;
                (Pose::Emote, self.rand(1_500, 4_000))
            }
            (Pose::Idle, n) => (if n % 2 == 0 { Pose::WalkLeft } else { Pose::WalkRight }, self.rand(4_000, 14_000)),
            _ => (Pose::Idle, self.rand(4_000, 12_000)),
        };
        self.set(pose, ms);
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

    #[test]
    fn an_hour_of_roaming_stays_on_screen_and_uses_every_pose() {
        let pet = crate::sprite::test_pet();
        let mut b = Brain::new("test", 42, 2.0, 800.0, 1000.0, pet.emotes.len());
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
            let mut b = Brain::new("test", 42, scale, 8000.0, 1000.0, 0);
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
        let mut b = Brain::new("test", 42, 2.0, 800.0, 1000.0, 1);
        for (from, goal, end) in [(0.0, 500.0, 500.0), (700.0, -50.0, 0.0), (300.0, 300.0, 300.0)] {
            (b.x, b.goal) = (from, Some(goal));
            let ms = (0..).step_by(33).find(|_| { b.step(33, 800.0, 1000.0); b.goal.is_none() }).unwrap();
            assert_eq!((b.x, b.pose), (end, Pose::Idle));
            assert!(ms < 5000);
        }
    }

    #[test]
    fn stays_put_while_looked_at() {
        let mut b = Brain::new("test", 42, 2.0, 800.0, 1000.0, 1);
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
        let new = || Brain::new("test", 7, 2.0, 800.0, 1000.0, 1);
        let (mut a, mut b) = (new(), new());
        assert!(!a.greet(&mut b, 0.0), "too soon after appearing");
        (a.meet_left, b.meet_left) = (0, 0);
        assert!(!a.greet(&mut b, 100.0), "too far apart");
        assert!(a.greet(&mut b, -10.0));
        assert_eq!((a.pose, b.pose), (Pose::Emote, Pose::Emote));
        assert!(!a.greet(&mut b, 0.0));
    }

    #[test]
    fn falls_back_to_the_floor_when_dropped() {
        let mut b = Brain::new("test", 7, 2.0, 800.0, 1000.0, 0);
        b.carry(16, 300.0, 200.0);
        assert_eq!((b.x, b.y), (300.0, 200.0));
        for _ in 0..300 {
            b.step(16, 800.0, 1000.0);
        }
        assert_eq!((b.y, b.vy), (1000.0, 0.0));
    }

    #[test]
    fn evolves_at_or_after_the_level() {
        let mut b = Brain::new("Charmander", 1, 2.0, 800.0, 1000.0, 0);
        b.xp = 15 * 15 * 10 - 1;
        assert_eq!(b.gain_xp(1), Event::Evolve { level: 16, into: "Charmeleon" });
        assert_eq!(b.gain_xp(1), Event::None);
        b.xp = 16 * 16 * 10 - 1;
        assert_eq!(b.gain_xp(1), Event::Evolve { level: 17, into: "Charmeleon" });
    }

    #[test]
    fn follows_the_taskbar_and_lands_after_a_hop() {
        let mut b = Brain::new("test", 1, 2.0, 800.0, 1078.0, 0);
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

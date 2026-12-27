//! Wild Pokémon on the taskbar: they stroll in as a shadow, can be battled, and then caught.

use super::*;
use crate::{brain::random, fetch, items, wild::{self, Fighter, Hit}};
use windows_sys::Win32::{System::SystemInformation::*, UI::Input::KeyboardAndMouse::*};

pub(super) struct Wild {
    pub me: Walker,
    level: u16,
    stage: Stage,
    /// Time spent in this stage.
    ms: u32,
    balls: u32,
    /// The ball in the air: a better one than usual, if any.
    ball: Option<&'static str>,
    /// It ate a berry, so it is easier to catch.
    calm: bool,
    /// The pet has already used a berry to get back up.
    revived: bool,
    /// The next round starts this much later, in ms.
    pause: u32,
    /// What it left on the ground when it was beaten.
    found: Option<&'static str>,
    /// Something in the bag helps to catch it.
    help: bool,
    /// What its card says.
    card: [String; 3],
}

enum Stage {
    /// Strolling around as a shadow.
    Roaming,
    /// This pet is running up to it.
    Challenged(HWND),
    /// `half` counts attacks started and attacks landed.
    Battle { pet: HWND, hits: Vec<Hit>, half: usize },
    /// Beaten, so a ball can be thrown.
    Tired,
    Ball { wobbles: u32, caught: bool },
    /// Fading out. The pet it beat, if any, lies on the floor for a moment.
    Leaving(Option<HWND>),
}

/// Its place in the list of downloads. No Pokémon has this name.
pub(super) const WILD: &str = "?";
/// The first one comes soon after the start.
pub(super) const FIRST_WILD: u32 = 3 * 60_000;
const NEXT_WILD: (u32, u32) = (20 * 60_000, 40 * 60_000);
const ROAM_MS: u32 = 120_000;
const TIRED_MS: u32 = 30_000;
const FADE_MS: u32 = 600;
const FAINT_MS: u32 = 3000;
/// Nobody is there to see one after this long without touching the computer.
const AWAY_MS: u32 = 120_000;
const BALLS: u32 = 3;
/// Holds the day on which a legendary one was last beaten.
const LEGEND_FILE: &str = "legend";

// Emotes of a pet dressed for battle.
const ATTACK: usize = 0;
const HURT: usize = 1;
const FAINT: usize = 2;
const ATTACK_2: usize = 3;
const EAT: usize = 4;
/// Time for a berry.
const EAT_MS: u32 = 1200;

impl App {
    /// `ms` have passed with the pets in sight. Lets a wild Pokémon turn up now and then.
    pub(super) fn look_for_wild(&mut self, ms: u32) {
        if sprite::creative() || self.wild.is_some() || self.downloads.iter().any(|d| d == WILD) || unsafe { idle_ms() } > AWAY_MS {
            return;
        }
        self.next_wild = self.next_wild.saturating_sub(ms);
        if self.next_wild > 0 {
            return;
        }
        self.next_wild = random(&mut self.seed, NEXT_WILD.0, NEXT_WILD.1);
        let night = !(6..20).contains(&unsafe { hour() });
        let (tracked, level) = (sprite::tracked(), self.strongest());
        if let Some(name) = wild::pick(level, night, tracked.as_deref(), event(), &sprite::names(), &mut self.seed) {
            self.start_download(WILD, move || fetch::fetch_wild(&name));
        }
    }

    fn strongest(&self) -> u16 {
        self.party.iter().map(|w| state::level(w.brain.xp)).max().unwrap_or(1)
    }

    /// Its art is here. Without it, someone else turns up soon.
    pub(super) fn wild_arrives(&mut self, result: Result<String, String>) {
        let scale = unsafe { scale(self.host) };
        let me = result.and_then(|name| {
            let mut pet = sprite::load_dir(&sprite::wild_dir(), scale)?;
            pet.shadow();
            unsafe { Walker::new(self.host, &name, pet, self.ground) }
        });
        let Ok(mut me) = me else {
            self.next_wild = 60_000;
            return;
        };
        me.shiny = sprite::wild_dir().join("shiny").is_file();
        me.alpha = 0;
        let level = wild::level(&me.name, self.strongest(), &mut self.seed);
        unsafe {
            if !self.hidden {
                ShowWindow(me.hwnd, SW_SHOWNOACTIVATE);
            }
            SetTimer(me.hwnd, 1, 16, None);
        }
        self.wild = Some(Wild {
            me, level, stage: Stage::Roaming, ms: 0, balls: BALLS, ball: None,
            calm: false, revived: false, pause: 0, found: None, help: false, card: Default::default(),
        });
    }

    pub(super) fn is_wild(&self, hwnd: HWND) -> bool {
        self.wild.as_ref().is_some_and(|w| w.me.hwnd == hwnd)
    }

    /// Send it away at once, with everything as before.
    pub(super) fn end_wild(&mut self) {
        if let Some(w) = self.wild.take() {
            self.drop_wild(w);
        }
    }

    fn drop_wild(&mut self, w: Wild) {
        if let Stage::Challenged(pet) | Stage::Battle { pet, .. } | Stage::Leaving(Some(pet)) = w.stage {
            self.release(pet);
        }
        if self.hover.is_some_and(|h| h.0 == w.me.hwnd) {
            self.hide_card();
        }
        unsafe { w.me.destroy() };
        let _ = std::fs::remove_dir_all(sprite::wild_dir());
    }

    /// The battle is over for this pet. Returns where it is in the party.
    fn release(&mut self, pet: HWND) -> Option<usize> {
        let i = self.party.iter().position(|w| w.hwnd == pet)?;
        let w = &mut self.party[i];
        (w.fighting, w.hp, w.brain.goal) = (false, None, None);
        let scale = w.brain.scale as usize;
        if let Ok(art) = sprite::load_dir(&w.art_dir(), scale) {
            w.wear(art, scale);
        }
        unsafe { SetTimer(pet, 1, 16, None) };
        Some(i)
    }

    pub(super) fn click_wild(&mut self) {
        let Some(mut w) = self.wild.take() else { return };
        match w.stage {
            Stage::Roaming => {
                if let Some(i) = self.nearest(&w.me)
                    && w.me.face(&mut self.party[i], self.ground.0)
                {
                    let pet = self.party[i].hwnd;
                    w.enter(Stage::Challenged(pet));
                    unsafe { SetTimer(pet, 1, 16, None) };
                }
            }
            Stage::Tired => self.throw(&mut w, None),
            _ => {}
        }
        unsafe { SetTimer(w.me.hwnd, 1, 16, None) };
        self.wild = Some(w);
    }

    /// Throw a ball, or a better one from the bag.
    fn throw(&mut self, w: &mut Wild, ball: Option<&'static str>) {
        let (wobbles, caught) = wild::throw_ball(wild::chance(&w.me.name, ball, w.calm), &mut self.seed);
        w.balls -= 1;
        w.ball = ball;
        let (bw, bh) = ball_box(&w.me.still(), w.me.brain.scale as usize);
        unsafe { w.me.make_canvas(bw, bh) };
        w.enter(Stage::Ball { wobbles, caught });
    }

    /// Use something from the bag on a beaten wild one.
    fn use_on_wild(&mut self, item: &'static str) {
        let Some(mut w) = self.wild.take() else { return };
        // It may have left while the menu was open.
        if matches!(w.stage, Stage::Tired) && !(item == items::RAZZ && w.calm) && items::take(item) {
            if item == items::RAZZ {
                w.calm = true;
                w.enter(Stage::Tired);
                w.me.play(EAT, EAT_MS);
            } else {
                self.throw(&mut w, Some(item));
            }
            unsafe { SetTimer(w.me.hwnd, 1, 16, None) };
            dex::refresh();
        }
        self.wild = Some(w);
    }

    /// The closest pet that is free to battle. Dragging another one closer chooses that one.
    fn nearest(&self, wild: &Walker) -> Option<usize> {
        (0..self.party.len())
            .filter(|i| self.party[*i].grab.is_none() && self.party[*i].evolving.is_none())
            .min_by_key(|i| (self.party[*i].centre() - wild.centre()).abs() as u32)
    }

    pub(super) unsafe fn tick_wild(&mut self) {
        let Some(mut w) = self.wild.take() else { return };
        unsafe {
            if self.hidden {
                w.me.last_tick = Instant::now();
                SetTimer(w.me.hwnd, 1, 1000, None);
                self.wild = Some(w);
                return;
            }
            w.ms += (w.me.last_tick.elapsed().as_millis() as u32).min(1000);
            let _ = w.me.step(self.ground);
            if !self.advance(&mut w) {
                return self.drop_wild(w);
            }
            if let Stage::Ball { wobbles, caught } = w.stage {
                let f = ball_frame(&w.me.still(), w.me.brain.scale as usize, w.ms, wobbles, caught, ball_color(w.ball));
                let (x, y) = (w.me.centre() as i32 - f.w as i32 / 2, w.me.brain.y as i32 - f.h as i32);
                w.me.show(&f.px, f.w, f.h, x, y, true);
            } else {
                w.me.paint();
            }
            self.update_wild_card(&mut w);
            let wait = match w.stage {
                Stage::Roaming if w.ms < FADE_MS => 33,
                Stage::Roaming | Stage::Tired => w.me.brain.wait(&w.me.pet, self.ground.1),
                _ => 33,
            };
            SetTimer(w.me.hwnd, 1, if self.hover.is_some_and(|h| h.0 == w.me.hwnd) { wait.min(100) } else { wait }, None);
            self.wild = Some(w);
        }
    }

    /// Move the encounter along. False when it is over.
    fn advance(&mut self, w: &mut Wild) -> bool {
        let ms = w.ms;
        match &mut w.stage {
            Stage::Roaming => {
                w.me.fade(ms * 255 / FADE_MS);
                if ms > ROAM_MS {
                    w.enter(Stage::Leaving(None));
                }
            }
            Stage::Challenged(pet) => {
                let pet = *pet;
                match self.party.iter_mut().find(|p| p.hwnd == pet) {
                    Some(p) if p.brain.goal.is_none() => {
                        let mine = Fighter::new(&p.name, state::level(p.brain.xp));
                        let hits = wild::battle(&mine, &Fighter::new(&w.me.name, w.level), [1.0; 2], &mut self.seed);
                        (p.hp, w.me.hp) = (Some(1.0), Some(1.0));
                        w.enter(Stage::Battle { pet, hits, half: 0 });
                    }
                    Some(_) => {}
                    None => w.enter(Stage::Leaving(None)),
                }
            }
            Stage::Battle { pet, hits, half } => {
                let pet = *pet;
                let Some(p) = self.party.iter_mut().find(|p| p.hwnd == pet) else {
                    w.enter(Stage::Leaving(None));
                    return true;
                };
                // About ten seconds, however many hits it takes.
                let turn = (10_000 / hits.len() as u32).clamp(200, 1000);
                let ms = ms.saturating_sub(w.pause);
                if ms == 0 && w.pause > 0 {
                    return true;
                }
                if *half < hits.len() * 2 && ms >= *half as u32 * turn / 2 {
                    let hit = &hits[*half / 2];
                    let (from, to) = if hit.by_pet { (p, &mut w.me) } else { (&mut w.me, p) };
                    if *half % 2 == 0 {
                        from.play(if *half % 8 < 4 { ATTACK } else { ATTACK_2 }, turn);
                    } else {
                        to.hp = Some(hit.left);
                        to.hit = Some((Instant::now(), hit.kind));
                        to.shown = None;
                        to.play(HURT, turn / 2);
                    }
                    *half += 1;
                    unsafe { SetTimer(pet, 1, 16, None) };
                } else if ms >= hits.len() as u32 * turn + 400 {
                    if hits.last().is_some_and(|h| h.by_pet) {
                        self.won(w, pet);
                    } else if !w.revived && items::take(items::ORAN) {
                        let left = [0.5, hits.iter().rev().find(|h| h.by_pet).map_or(1.0, |h| h.left)];
                        let mine = Fighter::new(&p.name, state::level(p.brain.xp));
                        *hits = wild::battle(&mine, &Fighter::new(&w.me.name, w.level), left, &mut self.seed);
                        (*half, w.ms, w.revived, w.pause) = (0, 0, true, EAT_MS);
                        (p.hp, p.shown) = (Some(left[0]), None);
                        p.play(EAT, EAT_MS);
                        let news = format!("{} ate an Oran Berry and got back up!", p.name);
                        unsafe { SetTimer(pet, 1, 16, None) };
                        self.announce(&news);
                    } else {
                        (p.hp, w.me.hp, w.me.shown) = (None, None, None);
                        p.feel("Dizzy", 180);
                        p.play(FAINT, FAINT_MS + 1000);
                        unsafe { SetTimer(pet, 1, 16, None) };
                        w.enter(Stage::Leaving(Some(pet)));
                    }
                }
            }
            Stage::Tired => {
                if ms > TIRED_MS {
                    w.enter(Stage::Leaving(None));
                }
            }
            Stage::Ball { wobbles, caught } => {
                if ms >= ball_ms(*wobbles) {
                    if *caught {
                        self.caught(w);
                        return false;
                    }
                    unsafe { w.me.make_canvas(w.me.pet.w, w.me.pet.h) };
                    let next = if w.balls > 0 { Stage::Tired } else { Stage::Leaving(None) };
                    w.enter(next);
                }
            }
            Stage::Leaving(pet) => {
                w.me.fade(255 - (ms * 255 / FADE_MS).min(255));
                return ms < if pet.is_some() { FAINT_MS } else { FADE_MS };
            }
        }
        true
    }

    fn won(&mut self, w: &mut Wild, pet: HWND) {
        w.me.hp = None;
        w.me.shown = None;
        w.found = items::find(&sprite::names(), &mut self.seed);
        w.found.into_iter().for_each(items::add);
        w.enter(Stage::Tired);
        if wild::is_legend(&w.me.name) {
            sprite::write(LEGEND_FILE, &today().to_string());
        }
        dex::refresh();
        if let Some(i) = self.release(pet) {
            self.party[i].feel("Joyous", 180);
            let brain = &mut self.party[i].brain;
            brain.celebrate();
            let event = brain.gain_xp(wild::reward(&w.me.name, w.level));
            brain.save();
            self.handle_event(i, event);
        }
    }

    /// It becomes a pet like the others.
    fn caught(&mut self, w: &Wild) {
        let (name, from) = (&w.me.name, sprite::wild_dir());
        let _ = std::fs::write(from.join("xp"), state::xp_at(w.level).to_string());
        if std::fs::rename(from, sprite::packs_dir().join(name)).is_err() {
            return self.announce(&format!("{name} could not be saved, so it got away."));
        }
        if sprite::tracked().as_ref() == Some(name) {
            sprite::track(None);
        }
        let star = if w.me.shiny { "\u{2605} Shiny " } else { "" };
        let place = if self.party.len() < sprite::PARTY && self.add(name).is_ok() {
            let new = self.party.last_mut().expect("just added");
            new.brain.x = w.me.brain.x;
            new.feel("Surprised", 60);
            new.brain.celebrate();
            "It joined your party."
        } else {
            "Your party is full, so it is waiting in the Pok\u{e9}dex."
        };
        self.save_party();
        self.announce(&format!("Gotcha! {star}{name} was caught. {place}"));
    }

    /// In the Pokédex if it is open, else next to the clock.
    pub(super) fn announce(&self, text: &str) {
        if !dex::tell(text) {
            balloon(self.host, text);
        }
    }

    fn update_wild_card(&mut self, w: &mut Wild) {
        let hwnd = w.me.hwnd;
        // Beaten: say what to do, unless the mouse is on another pet.
        if matches!(w.stage, Stage::Tired) && self.hover.is_none() {
            self.hover = Some((hwnd, Instant::now()));
        }
        let Some((_, since)) = self.hover.filter(|h| h.0 == hwnd) else { return };
        let Some(species) = wild::species(&w.me.name) else { return };
        let at = mouse();
        let (x, top) = w.me.corner();
        let over = at.x >= x && at.x < x + w.me.pet.w as i32 && at.y >= top && at.y < self.ground.1 as i32;
        let card = match w.stage {
            Stage::Roaming if over => {
                if since.elapsed().as_millis() < CARD_DELAY {
                    return;
                }
                let Some(i) = self.nearest(&w.me) else { return };
                let place = species.types.replace('/', " and ");
                let kind = if wild::is_legend(&w.me.name) { "legendary" } else { "wild" };
                [format!("A {kind} Pok\u{e9}mon!"), format!("Type: {place}"), format!("Click to battle it with {}", self.party[i].name)]
            }
            Stage::Tired => [
                format!("{}{} Lv. {}", if w.me.shiny { "\u{2605} " } else { "" }, w.me.name, w.level),
                match w.found {
                    _ if w.calm => "The berry calmed it: easier to catch".to_owned(),
                    Some(item) => format!("It dropped something: {item}!"),
                    None => format!("Type: {}", species.types.replace('/', " and ")),
                },
                if w.help {
                    format!("Click: Pok\u{e9}ball ({} left). Right-click: bag", w.balls)
                } else {
                    format!("Click it to throw a Pok\u{e9}ball ({} left)", w.balls)
                },
            ],
            _ => return self.hide_card(),
        };
        unsafe {
            let dpi = GetDpiForWindow(hwnd) as i32;
            let face = face_size(w.shows_face(), dpi).0;
            self.place_card(&w.me, 250 * dpi / 96 + face, 94 * dpi / 96);
            if w.card != card {
                w.card = card;
                InvalidateRect(self.card, null(), FALSE);
            }
            self.carded = None;
            ShowWindow(self.card, SW_SHOWNOACTIVATE);
        }
    }
}

impl Wild {
    fn enter(&mut self, stage: Stage) {
        (self.stage, self.ms) = (stage, 0);
        self.help = items::all().iter().any(|i| [items::GREAT, items::ULTRA].contains(&i.0) || i.0 == items::RAZZ && !self.calm);
    }

    /// Not while it is only a shadow.
    fn shows_face(&self) -> bool {
        matches!(self.stage, Stage::Tired) && sprite::has_face(&sprite::wild_dir())
    }

    pub(super) unsafe fn draw_card(&self, dc: HDC, dpi: i32) {
        let s = |n: i32| n * dpi / 96;
        let left = face_size(self.shows_face(), dpi).0;
        let (w, h) = (250 * dpi / 96 + left, 94 * dpi / 96);
        let line = |top, bottom| RECT { left: left + s(14), top: s(top), right: w - s(14), bottom: s(bottom) };
        unsafe {
            fill(dc, RECT { left: 0, top: 0, right: w, bottom: h }, BACK);
            if left > 0 {
                draw_face(dc, sprite::face(&sprite::wild_dir(), if self.calm { "Happy" } else { "Pain" }), dpi);
            }
            write(dc, &self.card[0], line(14, 38), s(16), FW_SEMIBOLD, TEXT, DT_LEFT);
            write(dc, &self.card[1], line(41, 59), s(12), FW_NORMAL, DIM, DT_LEFT);
            write(dc, &self.card[2], line(60, 78), s(12), FW_NORMAL, ACCENT, DT_LEFT);
        }
    }
}

impl Walker {
    fn play(&mut self, emote: usize, ms: u32) {
        self.brain.play(emote, ms);
    }

    fn fade(&mut self, alpha: u32) {
        let alpha = alpha.min(255) as u8;
        if self.alpha != alpha {
            (self.alpha, self.shown) = (alpha, None);
        }
    }

    /// Half the width of what can be seen of it.
    fn reach(&self) -> f32 {
        let f = self.still();
        let solid = |x: usize| (0..f.h).any(|y| f.px[y * f.w + x] != 0);
        (0..f.w).filter(|x| solid(*x)).map(|x| (x as f32 + 0.5 - f.w as f32 / 2.0).abs()).fold(0.0, f32::max)
    }

    /// Send `pet` running to a place next to this wild one, both dressed for battle and facing each other.
    /// False if art is missing.
    fn face(&mut self, pet: &mut Walker, screen: f32) -> bool {
        let scale = self.brain.scale as usize;
        let gap = self.reach() + pet.reach() + 6.0 * self.brain.scale;
        let half = pet.pet.w as f32 / 2.0;
        let mut on_the_left = pet.centre() < self.centre();
        if self.centre() - gap < half {
            on_the_left = false;
        } else if self.centre() + gap > screen - half {
            on_the_left = true;
        }
        let (Ok(mine), Ok(theirs)) = (
            sprite::load_battle(&pet.art_dir(), scale, on_the_left),
            sprite::load_battle(&sprite::wild_dir(), scale, !on_the_left),
        ) else { return false };
        pet.wear(mine, scale);
        self.wear(theirs, scale);
        (self.fighting, pet.fighting) = (true, true);
        self.brain.play(HURT, 300);
        pet.brain.goal = Some(self.centre() + if on_the_left { -gap } else { gap } - pet.pet.w as f32 / 2.0);
        true
    }
}

/// Everything that helps to catch a beaten one, to choose from.
pub(super) unsafe fn wild_menu(host: HWND) {
    let tired = |a: &mut App| a.wild.as_ref().filter(|w| matches!(w.stage, Stage::Tired)).map(|w| w.calm);
    let Some(Some(calm)) = with_app(tired) else { return };
    let help: Vec<_> = items::all().into_iter()
        .filter_map(|(item, n)| Some((item, n, match item {
            items::GREAT => "holds 1.5 times as often",
            items::ULTRA => "holds twice as often",
            items::RAZZ if !calm => "every ball holds more often",
            _ => return None,
        })))
        .collect();
    if help.is_empty() {
        return;
    }
    unsafe {
        let menu = CreatePopupMenu();
        for (i, (item, n, what)) in help.iter().enumerate() {
            AppendMenuW(menu, MF_STRING, i + 1, wide(&format!("{item} \u{d7}{n}: {what}")).as_ptr());
        }
        let at = mouse();
        SetForegroundWindow(host);
        let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_BOTTOMALIGN, at.x, at.y, 0, host, null()) as usize;
        DestroyMenu(menu);
        if picked > 0 {
            with_app(|a| a.use_on_wild(help[picked - 1].0));
        }
    }
}

/// How long nobody has touched the mouse or keyboard.
pub(super) unsafe fn idle_ms() -> u32 {
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    unsafe {
        if GetLastInputInfo(&mut last) == 0 { 0 } else { GetTickCount().wrapping_sub(last.dwTime) }
    }
}

unsafe fn hour() -> u16 {
    now().wHour
}

fn now() -> SYSTEMTIME {
    unsafe {
        let mut now = zeroed();
        GetLocalTime(&mut now);
        now
    }
}

fn today() -> u32 {
    let now = now();
    wild::day(now.wYear.into(), now.wMonth.into(), now.wDay.into())
}

/// What is special about today. The legendary visit is over once one was beaten.
pub fn event() -> Option<wild::Event> {
    if sprite::creative() {
        return None;
    }
    let beaten = || sprite::read(LEGEND_FILE).trim() == today().to_string();
    wild::event(today()).filter(|e| *e != wild::Event::Legend || !beaten())
}

// ── The Pokéball ────────────────────────────────────────────────────

const FLY_MS: u32 = 400;
const SUCK_MS: u32 = 400;
const DROP_MS: u32 = 300;
const WOBBLE_MS: u32 = 900;
const END_MS: u32 = 800;

fn ball_ms(wobbles: u32) -> u32 {
    FLY_MS + SUCK_MS + DROP_MS + WOBBLE_MS * wobbles + END_MS
}

/// Of its upper half.
fn ball_color(ball: Option<&str>) -> u32 {
    match ball {
        Some(items::GREAT) => 0xff38_78e0,
        Some(items::ULTRA) => 0xfff0_c020,
        _ => 0xffe0_3838,
    }
}

/// Room for the ball and the sparks around it, even over a tiny Pokémon.
fn ball_box(still: &Frame, scale: usize) -> (usize, usize) {
    (still.w.max(26 * scale), still.h.max(20 * scale))
}

/// The ball drops on it, pulls it in, falls to the floor and wobbles. Then it sparkles or bursts open.
fn ball_frame(still: &Frame, scale: usize, ms: u32, wobbles: u32, caught: bool, top: u32) -> Frame {
    let (w, h) = ball_box(still, scale);
    let mut out = Frame::new(w, h);
    let s = scale as f32;
    let head = still.px.iter().position(|p| *p != 0).unwrap_or(0) / still.w;
    let floor = h as f32 - 6.0 * s;
    let middle = (h as f32 - (still.h - head) as f32 / 2.0).min(floor);
    let part = |from: u32, len: u32| (ms.saturating_sub(from) as f32 / len as f32).min(1.0);
    let landed = FLY_MS + SUCK_MS + DROP_MS;
    let end = landed + WOBBLE_MS * wobbles;
    if ms < FLY_MS {
        paste(&mut out, still, 1.0, middle, false);
        ball(&mut out, middle * part(0, FLY_MS), s, 0.0, false, top);
    } else if ms < FLY_MS + SUCK_MS {
        paste(&mut out, still, 1.0 - part(FLY_MS, SUCK_MS), middle, true);
        ball(&mut out, middle, s, 0.0, false, top);
    } else if ms < landed {
        let t = part(FLY_MS + SUCK_MS, DROP_MS);
        ball(&mut out, middle + (floor - middle) * t * t, s, 0.0, false, top);
    } else if ms < end {
        // Rock once, then hold still for suspense.
        let t = (((ms - landed) % WOBBLE_MS) as f32 / 500.0).min(1.0);
        ball(&mut out, floor, s, (t * std::f32::consts::TAU).sin() * 0.5, false, top);
    } else if caught {
        ball(&mut out, floor, s, 0.0, true, top);
        let t = part(end, END_MS);
        for (x, y) in [(-9.0, -4.0), (0.0, -9.0), (9.0, -4.0)] {
            star(&mut out, w as f32 / 2.0 + x * s * (0.7 + 0.3 * t), floor + y * s * (0.7 + 0.3 * t), s, 1.0 - t);
        }
    } else {
        paste(&mut out, still, part(end, END_MS / 2), middle, ms < end + END_MS / 2);
    }
    out
}

/// Draw it `size` times as big around its middle.
fn paste(out: &mut Frame, f: &Frame, size: f32, middle: f32, white: bool) {
    if size <= 0.0 {
        return;
    }
    let (mx, top) = (out.w as f32 / 2.0, out.h as f32 - f.h as f32);
    for (i, px) in out.px.iter_mut().enumerate() {
        let (x, y) = ((i % out.w) as f32 + 0.5, (i / out.w) as f32 + 0.5);
        let (sx, sy) = ((x - mx) / size + f.w as f32 / 2.0, (y - middle) / size + middle - top);
        if sx >= 0.0 && sy >= 0.0 && (sx as usize) < f.w && (sy as usize) < f.h {
            let p = f.px[sy as usize * f.w + sx as usize];
            *px = if white { (p >> 24) * 0x0101_0101 } else { p };
        }
    }
}

/// An 11 art pixel wide Pokéball, turned by `angle`.
fn ball(out: &mut Frame, middle: f32, s: f32, angle: f32, dim: bool, top: u32) {
    let (sin, cos) = angle.sin_cos();
    // It rolls a little as it turns.
    let mx = out.w as f32 / 2.0 + angle * 3.0 * s;
    for (i, px) in out.px.iter_mut().enumerate() {
        // Whole art pixels, like the sprites.
        let x = (((i % out.w) as f32 + 0.5 - mx) / s).round();
        let y = (((i / out.w) as f32 + 0.5 - middle) / s).round();
        let far = (x * x + y * y).sqrt();
        if far > 5.6 {
            continue;
        }
        let v = y * cos - x * sin;
        let color = match () {
            _ if far < 1.5 => 0xffff_ffff,
            _ if far < 2.5 || far > 4.6 || v.abs() < 0.8 => 0xff20_2028,
            _ if v < 0.0 => top,
            _ => 0xfff0_f0f0,
        };
        *px = if dim { 0xff00_0000 | (color >> 1 & 0x7f_7f7f) + (color >> 2 & 0x3f_3f3f) } else { color };
    }
}

fn star(out: &mut Frame, mx: f32, my: f32, s: f32, light: f32) {
    let a = (light * 255.0) as u32;
    for (i, px) in out.px.iter_mut().enumerate() {
        let x = (((i % out.w) as f32 + 0.5 - mx) / s).round().abs();
        let y = (((i / out.w) as f32 + 0.5 - my) / s).round().abs();
        if x + y <= 2.0 && x * y == 0.0 {
            *px = a << 24 | a << 16 | (a * 220 / 255) << 8 | a * 80 / 255;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ball_swallows_it_and_gives_it_back_only_when_it_fails() {
        let mut still = Frame::new(80, 70);
        still.px[80 * 20..].fill(0xff10_2030);
        let at = |ms, caught| ball_frame(&still, 2, ms, 3, caught, ball_color(None));
        let shows_it = |f: Frame| f.px.contains(&0xff10_2030);
        let red = |f: &Frame| f.px.contains(&0xffe0_3838);
        assert!(shows_it(at(0, true)));
        let shut = FLY_MS + SUCK_MS + DROP_MS;
        for ms in (shut..shut + 3 * WOBBLE_MS).step_by(33) {
            assert!(red(&at(ms, true)) && !shows_it(at(ms, true)));
        }
        assert!(!shows_it(at(ball_ms(3) - 1, true)));
        assert_eq!(at(ball_ms(3) - 1, false).px, still.px);
        // Even a tiny one leaves room for the ball.
        let tiny = ball_frame(&Frame::new(4, 4), 2, shut, 1, true, ball_color(None));
        assert!(red(&tiny) && (tiny.w, tiny.h) == (52, 40));
    }
}

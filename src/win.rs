//! Windows: a small layered window per pet, and a hidden host window that owns the tray icon.
//! The compositor blends the pets, clicks on their transparent pixels fall through,
//! and they never take focus. Between ticks the thread is asleep.

use crate::{brain::{Brain, Event, Pose}, sprite::{self, FACE, Frame, Pet}, dex, effects, fetch, items, state, update::{self, Update}};
use std::{cell::RefCell, mem::{size_of, zeroed}, ptr::{null, null_mut}, sync::{Mutex, atomic::{AtomicBool, Ordering}}, time::{Duration, Instant}};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetErrorMode}, LibraryLoader::GetModuleHandleW, Registry::*, Threading::*},
        UI::{Accessibility::*, HiDpi::*, Shell::*, WindowsAndMessaging::*},
    },
    core::PCWSTR,
    w,
};

#[path = "encounter.rs"]
mod encounter;
pub use encounter::event;
use encounter::Wild;

#[link(name = "user32")]
unsafe extern "system" {
    fn SetCapture(hwnd: HWND) -> HWND;
    fn ReleaseCapture() -> i32;
}

pub struct App {
    host: HWND,
    party: Vec<Walker>,
    last_check: Option<Instant>,
    ground: (f32, f32),
    hidden: bool,
    /// Being downloaded.
    pub downloads: Vec<String>,
    card: HWND,
    /// The pet under the mouse, and since when.
    hover: Option<(HWND, Instant)>,
    /// What the card says now, to repaint only when that changes.
    carded: Option<(String, u32, &'static str)>,
    wild: Option<Wild>,
    /// Time until a wild Pokémon turns up.
    next_wild: u32,
    seed: u32,
    /// A pet, the stone it gets and what it becomes, once that is downloaded.
    stone: Option<(String, &'static str, &'static str)>,
}

/// One pet and its window.
struct Walker {
    hwnd: HWND,
    name: String,
    shiny: bool,
    pet: Pet,
    brain: Brain,
    dc: HDC,
    bitmap: HBITMAP,
    bits: *mut u32,
    last_tick: Instant,
    shown: Option<(((Pose, usize), usize), i32, i32)>,
    grab: Option<Grab>,
    /// The mouse is near while it stands still.
    near: bool,
    evolving: Option<Evolving>,
    /// It is in its Mega form until then.
    mega_until: Option<Instant>,
    /// In a battle, or about to be. Something else decides what it does.
    fighting: bool,
    /// Health to show above its head, from 0 to 1.
    hp: Option<f32>,
    /// When it was hit, and with which type of attack.
    hit: Option<(Instant, &'static str)>,
    /// How it feels, and until when.
    mood: Option<(&'static str, Instant)>,
    alpha: u8,
}

/// The left button is down on the pet. It is a click until the mouse has moved.
struct Grab {
    from: POINT,
    /// From the pet's top left corner to the mouse.
    offset: (i32, i32),
    moved: bool,
}

struct Evolving {
    since: Instant,
    into: Form,
    pet: Pet,
}

enum Form {
    Evolved(String),
    Mega,
    /// Back from Mega.
    Normal,
}

thread_local!(static APP: RefCell<Option<App>> = const { RefCell::new(None) });

/// Finished downloads, left here by their threads for the window thread to pick up.
static DONE: Mutex<Vec<(String, Result<String, String>)>> = Mutex::new(Vec::new());

const FALLBACK: &str = "Pikachu";
const MENU_FOLDER: usize = 1;
const MENU_QUIT: usize = 2;
const MENU_DEX: usize = 3;
const MENU_HOME: usize = 4;
const MENU_STARTUP: usize = 5;
const MENU_MEGA: usize = 6;
const MENU_UPDATE: usize = 7;
const MENU_REPORT: usize = 8;
const MENU_CREATIVE: usize = 9;
const MENU_PETS: usize = 100;

/// Before the name in the list of downloads: the rest of the art for a pet that is there already.
const MORE: &str = "+";
/// Its place in the list of downloads, like `WILD`.
const UPDATE: &str = "!";
/// Timer of the host window: look for a newer version soon after the start, then once a day.
const UPDATE_TIMER: usize = 1;
const FIRST_CHECK: u32 = 60_000;
const NEXT_CHECK: u32 = 24 * 60 * 60_000;
/// Updates by itself after nobody has used the computer for this long.
const UPDATE_IDLE: u32 = 5 * 60_000;
/// A new version that crashes this soon after the start is taken back.
const TRIAL: Duration = Duration::from_secs(8);
/// It may still update by itself. Once a try fails, the next one is after the next check.
static UPDATE_ALONE: AtomicBool = AtomicBool::new(true);
/// A newer version of this program, once one is found.
static NEWER: Mutex<Option<Update>> = Mutex::new(None);
/// Start the program again, once this one has let go of everything: a new version or the other mode.
static RESTART: AtomicBool = AtomicBool::new(false);
/// That is for a new version.
static UPDATED: AtomicBool = AtomicBool::new(false);
/// Open the Pokédex after that.
static THEN_DEX: AtomicBool = AtomicBool::new(false);
const OPEN_DEX: &str = "--pokedex";

/// Pet windows have this much spare width in pixels. Sliding the picture inside the window costs
/// half as much as moving the window. It must stay narrower than any pet, so that most of the
/// window is always on the pet's own screen.
const SLACK: i32 = 32;

const MEGA_TIME: Duration = Duration::from_secs(5 * 60);

/// A pet standing still looks at the mouse from this far, in pixels at 100% scaling.
const NEAR: f32 = 260.0;
/// How often it checks where the mouse is then, in ms.
const LOOK_MS: u32 = 150;

const WM_TRAYICON: u32 = WM_USER + 1;
const WM_FETCHED: u32 = WM_USER + 2;
const TRAY_UID: u32 = 1;

pub fn run(names: &[String]) {
    // Asked now, because an update moves this program out of the way.
    let exe = std::env::current_exe();
    unsafe {
        // A second copy would fight the first over the saved XP.
        if !FindWindowW(w!("tagalong_host"), null()).is_null() {
            return;
        }
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let present = sprite::give_classic();
        let eco = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            StateMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        };
        SetProcessInformation(
            GetCurrentProcess(), ProcessPowerThrottling, (&raw const eco).cast(), size_of_val(&eco) as u32,
        );

        let inst = GetModuleHandleW(null());
        let register = |name, proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT, cursor, style| {
            RegisterClassW(&WNDCLASSW {
                style,
                lpfnWndProc: Some(proc),
                hInstance: inst,
                hCursor: LoadCursorW(null_mut(), cursor),
                lpszClassName: name,
                ..zeroed()
            });
        };
        register(w!("tagalong_host"), host_wndproc, IDC_ARROW, 0);
        register(w!("tagalong"), wndproc, IDC_HAND, 0);
        register(w!("tagalong_card"), card_wndproc, IDC_ARROW, CS_HREDRAW | CS_VREDRAW);

        // Never shown. It owns the other windows, so they all close together.
        let host = CreateWindowExW(
            WS_EX_TOOLWINDOW, w!("tagalong_host"), w!("tagalong"), WS_POPUP,
            0, 0, 1, 1, null_mut(), null_mut(), inst, null(),
        );
        if host.is_null() {
            return alert("Could not create the pet's window.");
        }
        // Clicks pass through the card.
        let card = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("tagalong_card"), w!(""), WS_POPUP,
            0, 0, 1, 1, host, null_mut(), inst, null(),
        );
        SetLayeredWindowAttributes(card, 0, 255, LWA_ALPHA);
        // Windows 10 has no rounded corners and ignores this.
        let round = DWMWCP_ROUND;
        DwmSetWindowAttribute(card, DWMWA_WINDOW_CORNER_PREFERENCE as u32, (&raw const round).cast(), size_of_val(&round) as u32);

        let mut app = App {
            host,
            party: Vec::new(),
            last_check: None,
            ground: ground(),
            hidden: true,
            downloads: Vec::new(),
            card,
            hover: None,
            carded: None,
            wild: None,
            next_wild: encounter::FIRST_WILD,
            seed: std::time::UNIX_EPOCH.elapsed().map_or(1, |d| d.subsec_nanos()) | 1,
            stone: None,
        };
        for name in names {
            let _ = app.add(name);
        }
        if app.party.is_empty() && app.add(FALLBACK).is_err() {
            if let Err(e) = crate::fetch::fetch(FALLBACK, None).and_then(|name| app.add(&name)) {
                if sprite::creative() {
                    // Without a pet there is no menu to leave it.
                    let _ = sprite::set_creative(false, &[]);
                    return alert(&format!("Creative mode could not start, so it is off again. Your pets are back the next time you start tagalong.\n\n{e}"));
                }
                return alert(&format!("No pets installed.\n\nRun: tagalong fetch pikachu\n\n{e}"));
            }
        }
        APP.set(Some(app));

        add_tray(host);
        if present && !sprite::creative() {
            balloon(host, "A present for you: Classic Pikachu, as round as in the first games! Bring it out from the Pok\u{e9}dex.");
        }
        watch_taskbar();
        SetTimer(host, UPDATE_TIMER, FIRST_CHECK, None);
        if std::env::args().any(|a| a == OPEN_DEX) {
            dex::show(host);
        }

        let mut msg = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            // Tab, Enter and Esc in the Pokédex.
            let dex = dex::window();
            if dex.is_null() || IsDialogMessageW(dex, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    if RESTART.load(Ordering::Relaxed)
        && let Ok(exe) = exe
        && let Err(e) = start_again(&exe)
    {
        alert(&format!("tagalong could not start again by itself. Please start it yourself.\n\n{e}"));
    }
}

fn start_again(exe: &std::path::Path) -> std::io::Result<()> {
    let start = || std::process::Command::new(exe).args(THEN_DEX.load(Ordering::Relaxed).then_some(OPEN_DEX)).spawn();
    if !UPDATED.load(Ordering::Relaxed) {
        return start().map(drop);
    }
    // Nobody may be there to notice that a new version does not work, or to close an error message of Windows.
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS) };
    let works = start().is_ok_and(|mut new| {
        std::thread::sleep(TRIAL);
        !matches!(new.try_wait(), Ok(Some(end)) if !end.success())
    });
    if works {
        return Ok(());
    }
    NEWER.lock().unwrap().iter().for_each(update::mark_bad);
    update::undo(exe)?;
    start().map(drop)
}

pub fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok()?.as_mut().map(f))
}

/// Run `f` on one pet, then show the result.
fn with_pet(hwnd: HWND, f: impl FnOnce(&mut App, usize)) {
    with_app(|a| {
        if let Some(i) = a.party.iter().position(|w| w.hwnd == hwnd) {
            f(a, i);
            unsafe { a.tick(i) };
        }
    });
}

impl App {
    unsafe fn tick(&mut self, i: usize) {
        unsafe {
            let since = self.last_check.map_or(900, |t| t.elapsed().as_millis() as u32);
            if since >= 900 {
                self.last_check = Some(Instant::now());
                self.ground = ground();
                let busy = out_of_sight();
                if busy != self.hidden {
                    self.hidden = busy;
                    for w in self.party.iter().chain(self.wild.as_ref().map(|w| &w.me)) {
                        ShowWindow(w.hwnd, if busy { SW_HIDE } else { SW_SHOWNOACTIVATE });
                    }
                }
                self.update_alone();
                if !busy {
                    // Not counting time the computer was asleep.
                    self.look_for_wild(since.min(2000));
                }
            }
            let hwnd = self.party[i].hwnd;
            if self.hidden {
                self.hide_card();
                self.party[i].last_tick = Instant::now();
                SetTimer(hwnd, 1, 1000, None);
                return;
            }
            let event = self.party[i].step(self.ground);
            self.handle_event(i, event);
            if self.party[i].evolving.as_ref().is_some_and(|e| e.since.elapsed().as_millis() as u32 >= EVOLVE_MS) {
                let news = self.party[i].finish_evolving();
                self.save_party();
                if let Some(news) = news {
                    self.announce(&news);
                }
            }
            let w = &mut self.party[i];
            if w.evolving.is_none() && w.grab.is_none() && !w.fighting && w.mega_until.is_some_and(|t| t <= Instant::now()) && !w.transform(Form::Normal) {
                // Its normal art is gone. Try again later, not on every tick.
                w.mega_until = Some(Instant::now() + MEGA_TIME);
            }
            self.greet(i);
            self.party[i].paint();
            if self.hover.is_some_and(|h| h.0 == hwnd) {
                self.update_card(i);
            }
            let w = &self.party[i];
            let wait = if w.evolving.is_some() || w.grab.as_ref().is_some_and(|g| g.moved) { 16 } else { w.brain.wait(&w.pet, self.ground.1) };
            let wait = if w.hit.is_some() { wait.min(33) } else if w.near { wait.min(LOOK_MS) } else { wait };
            SetTimer(hwnd, 1, if self.hover.is_some_and(|h| h.0 == hwnd) { wait.min(100) } else { wait }, None);
        }
    }

    fn greet(&mut self, i: usize) {
        for j in (0..self.party.len()).filter(|j| *j != i) {
            let [a, b] = self.party.get_disjoint_mut([i, j]).expect("two different pets");
            let busy = |w: &Walker| w.grab.is_some() || w.evolving.is_some() || w.fighting;
            let gap = a.centre() - b.centre();
            if !busy(a) && !busy(b) && a.brain.greet(&mut b.brain, gap) {
                // The other pet may be in a long nap between ticks.
                unsafe { SetTimer(b.hwnd, 1, 16, None) };
                return;
            }
        }
    }

    /// Checked against the pet's whole box, because the mouse "leaves" whenever a frame is see-through under it.
    unsafe fn update_card(&mut self, i: usize) {
        let Some((_, since)) = self.hover else { return };
        let p = &mut self.party[i];
        let (x, top) = p.corner();
        let (w, floor) = (p.pet.w as i32, self.ground.1 as i32);
        unsafe {
            let at = mouse();
            if at.x < x || at.x >= x + w || at.y < top || at.y >= floor || p.grab.is_some() || p.evolving.is_some() || p.fighting {
                return self.hide_card();
            }
            p.brain.stay();
            if since.elapsed().as_millis() < CARD_DELAY {
                return;
            }
            let dpi = GetDpiForWindow(p.hwnd) as i32;
            let mood = self.mood(i);
            let p = &self.party[i];
            let (cw, ch) = card_size(&p.name, sprite::has_face(&p.art_dir()), dpi);
            self.place_card(p, cw, ch);
            let now = Some((p.title().to_owned(), p.brain.xp, mood));
            if self.carded != now {
                self.carded = now;
                InvalidateRect(self.card, null(), FALSE);
            }
            ShowWindow(self.card, SW_SHOWNOACTIVATE);
        }
    }

    /// How a pet feels now: one of `sprite::FACES`.
    fn mood(&self, i: usize) -> &'static str {
        let w = &self.party[i];
        match w.mood {
            Some((mood, until)) if until > Instant::now() => mood,
            _ if w.brain.pose == Pose::Sleep => "Sigh",
            _ if w.brain.pose == Pose::Emote => "Happy",
            _ if self.wild.is_some() => "Determined",
            _ => "Normal",
        }
    }

    /// Just above the pet's head, and those of any pets beside it. Boxes are taller, to fit every emote.
    unsafe fn place_card(&self, w: &Walker, cw: i32, ch: i32) {
        let beside = self.party.iter().filter(|p| (p.centre() - w.centre()).abs() < cw as f32 / 2.0);
        let top = beside.chain([w]).map(|p| p.corner().1 + p.head() as i32).min().unwrap_or(0);
        unsafe {
            let cx = (w.centre() as i32 - cw / 2).clamp(0, (self.ground.0 as i32 - cw).max(0));
            let cy = (top - ch - 8 * GetDpiForWindow(w.hwnd) as i32 / 96).max(0);
            SetWindowPos(self.card, HWND_TOPMOST, cx, cy, cw, ch, SWP_NOACTIVATE);
        }
    }

    fn hide_card(&mut self) {
        if self.hover.take().is_some() {
            unsafe { ShowWindow(self.card, SW_HIDE) };
        }
    }

    fn is_out(&self, name: &str) -> bool {
        self.party.iter().any(|w| w.name == name || matches!(&w.evolving, Some(Evolving { into: Form::Evolved(into), .. }) if into == name))
    }

    pub fn names_out(&self) -> Vec<String> {
        self.party.iter().map(|w| w.name.clone()).collect()
    }

    fn save_party(&self) {
        sprite::save(&self.names_out());
        dex::refresh();
    }

    pub fn save_xp(&self) {
        self.party.iter().for_each(|w| w.brain.save());
    }

    /// Bring an installed pet out onto the taskbar.
    fn add(&mut self, name: &str) -> Result<(), String> {
        if self.is_out(name) {
            return Err(format!("{name} is already out."));
        }
        if self.party.len() >= sprite::PARTY {
            return Err(format!("{name} is ready, but {} are out already. Send one home first.", sprite::PARTY));
        }
        let pet = sprite::load(name, unsafe { scale(self.host) })?;
        let w = unsafe { Walker::new(self.host, name, pet, self.ground)? };
        unsafe {
            if !self.hidden {
                ShowWindow(w.hwnd, SW_SHOWNOACTIVATE);
            }
            SetTimer(w.hwnd, 1, 16, None);
        }
        self.party.push(w);
        if !fetch::is_complete(&sprite::packs_dir().join(name)) && crate::pokedex::lookup(name).is_some() {
            let name = name.to_owned();
            self.start_download(&format!("{MORE}{name}"), move || fetch::complete(&name));
        }
        Ok(())
    }

    /// The last pet stays, so there is always one to click.
    fn send_home(&mut self, name: &str) {
        if self.party.len() > 1
            && let Some(i) = self.party.iter().position(|w| w.name == name)
        {
            self.hide_card();
            let w = self.party.remove(i);
            w.brain.save();
            unsafe { w.destroy() };
        }
    }

    /// The display's scaling changed.
    fn rescale(&mut self) {
        self.end_wild();
        self.ground = ground();
        let scale = unsafe { scale(self.host) };
        for w in &mut self.party {
            if w.brain.scale == scale as f32 {
                continue;
            }
            if w.evolving.is_some() {
                w.finish_evolving();
            }
            if let Ok(pet) = sprite::load_dir(&w.art_dir(), scale) {
                w.wear(pet, scale);
            }
        }
        self.save_party();
    }

    fn handle_event(&mut self, i: usize, event: Event) {
        if sprite::creative() {
            return;
        }
        let w = &self.party[i];
        let (level, into) = match event {
            Event::None => return,
            Event::LevelUp(level) => (level, None),
            Event::Evolve { level, into } => (level, Some(into)),
        };
        w.brain.save();
        self.party[i].feel("Inspired", 60);
        let w = &self.party[i];
        // With its evolved form already walking around, it waits.
        if let Some(into) = into.filter(|into| w.evolving.is_none() && !w.fighting && !self.is_out(into))
            && self.has_form(into, w.shiny)
            && self.party[i].transform(Form::Evolved(into.to_owned()))
        {
            return;
        }
        self.announce(&format!("{} grew to Lv. {level}!", self.party[i].name));
        // Have the next form ready a level early, so evolving never has to wait for a download.
        if let Some((into, at)) = state::evolution(&self.party[i].name)
            && level + 1 >= at
            && !self.has_form(into, self.party[i].shiny)
        {
            self.download(into, Some(self.party[i].shiny));
        }
    }

    /// Installed, and shiny if it has to be.
    fn has_form(&self, name: &str, shiny: bool) -> bool {
        sprite::names().iter().any(|n| n == name) && (!shiny || state::is_shiny(name))
    }

    /// Give a pet that is out something from the bag. Returns what to tell the user, if that is not clear already.
    pub fn use_item(&mut self, name: &str, item: &'static str) -> Option<String> {
        let Some(i) = self.party.iter().position(|w| w.name == name) else {
            return Some(format!("Bring {name} out first."));
        };
        if self.party[i].evolving.is_some() || self.party[i].fighting {
            return Some(format!("{name} is busy."));
        }
        if item == items::CANDY {
            if items::take(item) {
                let brain = &mut self.party[i].brain;
                let (have, need) = state::progress(brain.xp);
                let event = brain.gain_xp(need - have);
                if !brain.act("Eat") {
                    brain.cheer();
                }
                self.handle_event(i, event);
            }
            return None;
        }
        let into = state::stones(name).into_iter().find(|s| s.0 == item)?.1;
        if self.is_out(into) {
            return Some(format!("{into} is out already. Send it home first."));
        }
        if self.has_form(into, self.party[i].shiny) {
            return self.evolve_by_stone(name, item, into);
        }
        if self.stone.is_some() {
            return Some("One stone at a time.".to_owned());
        }
        self.stone = Some((name.to_owned(), item, into));
        self.download(into, Some(self.party[i].shiny));
        Some(format!("The {item} starts to glow\u{2026}"))
    }

    fn evolve_by_stone(&mut self, name: &str, item: &'static str, into: &str) -> Option<String> {
        let out = self.is_out(into);
        let ready = self.party.iter_mut().find(|w| w.name == name && w.evolving.is_none() && !w.fighting && !out);
        // The stone is used up only if this works.
        if items::count(item) > 0 && ready.is_some_and(|w| w.transform(Form::Evolved(into.to_owned()))) {
            items::take(item);
            dex::refresh();
            return None;
        }
        Some(format!("{name} could not evolve just now. You still have the {item}."))
    }

    /// Get the newer version and put it in place. If `alone`, nobody asked for it, so an error stays empty.
    fn install_update(&mut self, alone: bool) {
        if let Some(update) = NEWER.lock().unwrap().clone() {
            self.start_download(UPDATE, move || {
                let exe = std::env::current_exe().map_err(|e| e.to_string());
                let result = exe.and_then(|exe| update::install(&update, &exe));
                result.map(|_| String::new()).map_err(|e| if alone { String::new() } else { e })
            });
        }
    }

    /// Update when nobody is looking and nothing is going on that a restart would end.
    fn update_alone(&mut self) {
        let quiet = self.wild.is_none() && self.downloads.is_empty() && dex::window().is_null()
            && self.party.iter().all(|w| w.mega_until.is_none() && w.evolving.is_none() && w.grab.is_none())
            && unsafe { encounter::idle_ms() } > UPDATE_IDLE;
        if quiet && NEWER.lock().unwrap().as_ref().is_some_and(|u| !update::is_bad(u)) && UPDATE_ALONE.swap(false, Ordering::Relaxed) {
            self.install_update(true);
        }
    }

    /// Mega Evolve a pet that is out, or change it back.
    fn mega_evolve(&mut self, name: &str) {
        let Some(mega) = state::mega(name) else { return };
        let Some(w) = self.party.iter_mut().find(|w| w.name == name && w.evolving.is_none() && !w.fighting) else { return };
        if w.mega_until.is_some() {
            w.transform(Form::Normal);
        } else if !(state::has_mega_art(name) && w.transform(Form::Mega)) {
            let name = name.to_owned();
            self.start_download(mega.title, move || crate::fetch::fetch_mega(&name));
        }
    }

    fn download(&mut self, name: &str, shiny: Option<bool>) {
        let query = name.to_owned();
        self.start_download(name, move || crate::fetch::fetch(&query, shiny));
    }

    fn start_download(&mut self, name: &str, job: impl FnOnce() -> Result<String, String> + Send + 'static) {
        if self.downloads.iter().any(|d| d == name) {
            return;
        }
        self.downloads.push(name.to_owned());
        let (name, host) = (name.to_owned(), self.host as usize);
        std::thread::spawn(move || {
            let result = job();
            DONE.lock().unwrap().push((name, result));
            unsafe { PostMessageW(host as HWND, WM_FETCHED, 0, 0) };
        });
    }

    /// Returns what to tell the user, if anything.
    fn fetched(&mut self, name: &str, result: Result<String, String>) -> Option<Result<String, String>> {
        let at = self.downloads.iter().position(|d| d == name)?;
        self.downloads.remove(at);
        if name == encounter::WILD {
            self.wild_arrives(result);
            return None;
        }
        // Without it, the pet stays as it is, and this is tried again the next time it comes out.
        if let Some(name) = name.strip_prefix(MORE) {
            let ready = |w: &&mut Walker| w.name == name && w.evolving.is_none() && !w.fighting && w.grab.is_none();
            if let Some(w) = self.party.iter_mut().find(ready)
                && result.is_ok()
                && let scale = w.brain.scale as usize
                && let Ok(art) = sprite::load_dir(&w.art_dir(), scale)
            {
                w.wear(art, scale);
            }
            return None;
        }
        if let Some(w) = self.party.iter_mut().find(|w| state::mega(&w.name).is_some_and(|m| m.title == name)) {
            return match result {
                Err(e) => Some(Err(e)),
                Ok(_) if w.evolving.is_some() || w.fighting || w.transform(Form::Mega) => None,
                Ok(_) => Some(Err(format!("The art for {name} could not be read."))),
            };
        }
        if sprite::creative() {
            return Some(match result {
                Ok(_) => self.join(name),
                Err(_) => Err(format!("{name} could not be downloaded. Check your internet connection.")),
            });
        }
        // No shiny art for the next form: it evolves into the normal colours.
        let usable = sprite::names().iter().any(|n| n == name);
        if let Some((pet, item, into)) = self.stone.take_if(|s| s.2 == name) {
            return match result {
                Err(_) if !usable => Some(Err(format!("{into} could not be downloaded. You still have the {item}."))),
                _ => self.evolve_by_stone(&pet, item, into).map(Err),
            };
        }
        let ready = self.party.iter().position(|w| {
            w.evolving.is_none() && !w.fighting
                && state::evolution(&w.name).is_some_and(|(into, at)| into == name && state::level(w.brain.xp) >= at)
        });
        if let Some(i) = ready
            && usable
            && !self.is_out(name)
        {
            self.party[i].transform(Form::Evolved(name.to_owned()));
        }
        None
    }

    /// Bring a pet out, or send it home. Either way, returns what happened.
    pub fn toggle(&mut self, name: &str) -> Result<String, String> {
        if !self.is_out(name) {
            return self.join(name);
        }
        if self.party.iter().any(|w| w.name == name && w.fighting) {
            return Err(format!("{name} is in a battle."));
        }
        if self.party.len() == 1 {
            return Err(format!("{name} is the only one out, so it stays."));
        }
        self.send_home(name);
        self.save_party();
        Ok(format!("{name} went home."))
    }

    /// Creative mode: like `toggle`, but for any Pokémon. Downloads it first if needed.
    pub fn pick(&mut self, name: &str) -> Result<String, String> {
        if self.is_out(name) || sprite::names().iter().any(|n| n == name) {
            return self.toggle(name);
        }
        if self.party.len() >= sprite::PARTY {
            return Err(format!("{} are out already. Send one home first.", sprite::PARTY));
        }
        self.download(name, Some(false));
        Ok(format!("Getting {name}\u{2026}"))
    }

    fn join(&mut self, name: &str) -> Result<String, String> {
        self.add(name)?;
        self.save_party();
        Ok(format!("{}{name} joined your party!", if state::is_shiny(name) { "\u{2605} Shiny! " } else { "" }))
    }
}

impl Walker {
    unsafe fn new(host: HWND, name: &str, pet: Pet, (screen, floor): (f32, f32)) -> Result<Self, String> {
        unsafe {
            let scale = scale(host);
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("tagalong"), w!("tagalong"), WS_POPUP,
                0, 0, 1, 1, host, null_mut(), GetModuleHandleW(null()), null(),
            );
            if hwnd.is_null() {
                return Err("Could not create the pet's window.".into());
            }
            // Pets added together start at different places.
            let seed = std::time::UNIX_EPOCH.elapsed().map_or(1, |d| d.subsec_nanos()) ^ hwnd as u32;
            let mut w = Walker {
                hwnd,
                name: name.to_owned(),
                shiny: state::is_shiny(name),
                brain: Brain::new(name, seed, scale as f32, screen - pet.w as f32, floor, &pet.tricks),
                pet,
                dc: CreateCompatibleDC(null_mut()),
                bitmap: null_mut(),
                bits: null_mut(),
                last_tick: Instant::now(),
                shown: None,
                grab: None,
                near: false,
                evolving: None,
                mega_until: None,
                fighting: false,
                hp: None,
                hit: None,
                mood: None,
                alpha: 255,
            };
            w.make_canvas(w.pet.w, w.pet.h);
            Ok(w)
        }
    }

    /// Top left of the pet's box on screen. It walks in whole art pixels.
    fn corner(&self) -> (i32, i32) {
        let scale = self.brain.scale;
        (((self.brain.x / scale).floor() * scale) as i32, self.brain.y as i32 - self.pet.h as i32)
    }

    fn centre(&self) -> f32 {
        self.brain.x + self.pet.w as f32 / 2.0
    }

    unsafe fn destroy(self) {
        unsafe {
            DestroyWindow(self.hwnd);
            DeleteDC(self.dc);
            DeleteObject(self.bitmap);
        }
    }

    /// The art for how it looks now.
    fn art_dir(&self) -> std::path::PathBuf {
        if self.mega_until.is_some() { sprite::mega_dir(&self.name) } else { sprite::packs_dir().join(&self.name) }
    }

    /// The first row of its box that shows something when it stands still.
    fn head(&self) -> usize {
        let f = &self.pet.anims[Pose::Idle as usize].frames[0].0;
        self.pet.scale * (f.px.iter().position(|p| *p != 0).unwrap_or(0) / f.w)
    }

    /// What the card calls it.
    fn title(&self) -> &str {
        self.mega_until.and_then(|_| state::mega(&self.name)).map_or(&self.name, |m| m.title)
    }

    fn feel(&mut self, mood: &'static str, seconds: u64) {
        self.mood = Some((mood, Instant::now() + Duration::from_secs(seconds)));
    }

    /// Standing still, it turns to the mouse, but never away from the viewer.
    fn look(&mut self) {
        self.near = false;
        self.brain.look = 0;
        if self.brain.pose != Pose::Idle || self.fighting || self.pet.looks.is_empty() {
            return;
        }
        let at = mouse();
        let (dx, dy) = (at.x as f32 - self.centre(), at.y as f32 - (self.brain.y - self.pet.h as f32 / 2.0));
        self.near = dx.hypot(dy) < NEAR * unsafe { GetDpiForWindow(self.hwnd) } as f32 / 96.0;
        if self.near {
            self.brain.look = look(dx, dy.abs().max(self.pet.w as f32 / 2.0));
        }
    }

    /// How it looks standing still.
    fn still(&self) -> Frame {
        self.pet.anims[Pose::Idle as usize].frames[0].0.enlarged(self.pet.scale)
    }

    fn step(&mut self, (screen, floor): (f32, f32)) -> Event {
        let dt = self.last_tick.elapsed().as_millis() as u32;
        self.last_tick = Instant::now();
        let width = (screen - self.pet.w as f32).max(0.0);
        if let Some(g) = self.grab.as_ref().filter(|g| g.moved) {
            let at = mouse();
            let (x, y) = ((at.x - g.offset.0) as f32, (at.y - g.offset.1 + self.pet.h as i32) as f32);
            self.brain.carry(dt, x.clamp(0.0, width), y.min(floor));
            return Event::None;
        }
        if self.evolving.is_some() || self.fighting && self.brain.goal.is_none() {
            self.brain.stay();
        }
        let event = self.brain.step(dt, width, floor);
        self.look();
        event
    }

    unsafe fn paint(&mut self) {
        if let Some(e) = &self.evolving {
            let f = evolve_frame(&self.still(), &e.pet.anims[Pose::Idle as usize].frames[0].0.enlarged(e.pet.scale), e.since.elapsed().as_millis() as u32);
            let (x, y) = (self.centre() as i32 - f.w as i32 / 2, self.brain.y as i32 - f.h as i32);
            unsafe { self.show(&f.px, f.w, f.h, x, y, true) };
            return;
        }
        let frame = self.brain.frame(&self.pet);
        let (mut x, y) = self.corner();
        if let Some((since, _)) = self.hit {
            let ms = since.elapsed().as_millis() as u32;
            // It shakes at first.
            if ms < effects::MS / 2 {
                x += if ms / 50 % 2 == 0 { 2 } else { -2 } * self.brain.scale as i32;
            } else if ms >= effects::MS {
                self.hit = None;
            }
            self.shown = None;
        }
        let new = Some(((self.brain.shows(), frame), x, y));
        if self.shown == new {
            return;
        }
        let moved = self.shown.is_none_or(|s| (s.1.div_euclid(SLACK), s.2) != (x.div_euclid(SLACK), y));
        unsafe { self.show(&self.brain.frame_pixels(&self.pet), self.pet.w, self.pet.h, x, y, moved) };
        self.shown = new;
    }

    /// `px` must be the size the canvas was made for.
    unsafe fn show(&self, px: &[u32], w: usize, h: usize, x: i32, y: i32, moved: bool) {
        unsafe {
            let shift = x.rem_euclid(SLACK);
            let size = SIZE { cx: w as i32 + SLACK, cy: h as i32 };
            let bits = std::slice::from_raw_parts_mut(self.bits, size.cx as usize * h);
            for (to, from) in bits.chunks_exact_mut(size.cx as usize).zip(px.chunks_exact(w)) {
                to.fill(0);
                to[shift as usize..][..w].copy_from_slice(from);
            }
            if let Some(hp) = self.hp {
                let s = self.brain.scale as usize;
                let (left, top) = (shift as usize + w / 2 - 11 * s, self.head().saturating_sub(6 * s));
                let color = if hp > 0.5 { 0xff58_d068 } else if hp > 0.2 { 0xfff0_c040 } else { 0xffe8_5040 };
                for (y, row) in bits.chunks_exact_mut(size.cx as usize).skip(top).take(4 * s).enumerate() {
                    for (x, p) in row.iter_mut().skip(left).take(22 * s).enumerate() {
                        let edge = x < s || x >= 21 * s || y < s || y >= 3 * s;
                        *p = if edge || (x - s) as f32 >= 20.0 * s as f32 * hp { 0xff20_242a } else { color };
                    }
                }
            }
            if let Some((since, kind)) = self.hit {
                let (s, head) = (self.brain.scale, self.head());
                let middle = (shift + w as i32 / 2, (head + h) as i32 / 2);
                let reach = (h - head) as f32 / 2.0 + 6.0 * s;
                effects::draw(bits, size.cx as usize, middle, reach, s as i32, kind, since.elapsed().as_millis() as u32);
            }
            let at = POINT { x: x - shift, y };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: self.alpha, AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(
                self.hwnd, null_mut(), if moved { &at } else { null() }, &size, self.dc, &POINT { x: 0, y: 0 }, 0, &blend, ULW_ALPHA,
            );
        }
    }

    unsafe fn make_canvas(&mut self, w: usize, h: usize) {
        unsafe {
            let (bitmap, bits) = canvas(self.dc, w as i32 + SLACK, h as i32);
            DeleteObject(self.bitmap);
            (self.bitmap, self.bits, self.shown) = (bitmap, bits, None);
        }
    }

    fn wear(&mut self, pet: Pet, scale: usize) {
        self.brain.x += (self.pet.w as f32 - pet.w as f32) / 2.0;
        self.brain.scale = scale as f32;
        self.brain.set_tricks(&pet.tricks);
        self.pet = pet;
        unsafe { self.make_canvas(self.pet.w, self.pet.h) };
    }

    /// Start the scene that ends in `into`. False if there is no art for it.
    fn transform(&mut self, into: Form) -> bool {
        let scale = self.brain.scale as usize;
        let art = match &into {
            Form::Evolved(name) => sprite::load(name, scale),
            Form::Mega => sprite::load_dir(&sprite::mega_dir(&self.name), scale),
            Form::Normal => sprite::load(&self.name, scale),
        };
        let Ok(pet) = art else { return false };
        unsafe { self.make_canvas(self.pet.w.max(pet.w), self.pet.h.max(pet.h)) };
        self.evolving = Some(Evolving { since: Instant::now(), into, pet });
        true
    }

    /// Returns what to announce.
    fn finish_evolving(&mut self) -> Option<String> {
        let e = self.evolving.take()?;
        let news = match e.into {
            Form::Evolved(into) => {
                state::carry_xp(self.brain.xp, &into);
                self.brain.set_name(&into);
                self.shiny = state::is_shiny(&into);
                self.feel("Inspired", 180);
                let old = std::mem::replace(&mut self.name, into);
                Some(format!("{old} evolved into {}!", self.name))
            }
            Form::Mega => { self.mega_until = Some(Instant::now() + MEGA_TIME); None }
            Form::Normal => { self.mega_until = None; None }
        };
        self.wear(e.pet, self.brain.scale as usize);
        self.brain.celebrate();
        news
    }
}

/// Which way to turn, as in `Brain::look`, for something `dx` to the right and `dy` away up or down.
fn look(dx: f32, dy: f32) -> usize {
    match dx / dy {
        r if r < -1.8 => 1,
        r if r < -0.5 => 2,
        r if r <= 0.5 => 0,
        r if r <= 1.8 => 3,
        _ => 4,
    }
}

/// A top-down 32-bit bitmap, selected into `dc`.
pub unsafe fn canvas(dc: HDC, w: i32, h: i32) -> (HBITMAP, *mut u32) {
    unsafe {
        let mut info: BITMAPINFO = zeroed();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..zeroed()
        };
        let mut bits = null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        assert!(!bitmap.is_null(), "out of memory for a tiny bitmap");
        SelectObject(dc, bitmap);
        (bitmap, bits.cast())
    }
}

const EVOLVE_MS: u32 = 3000;

/// Turns white, flickers between the two shapes faster and faster, then the new form fades in.
fn evolve_frame(old: &Frame, new: &Frame, ms: u32) -> Frame {
    let (from, white) = match ms {
        0..700 => (old, ms * 255 / 700),
        700..2100 => {
            let t = (ms - 700) as f32 / 1400.0;
            (if (t * t * 8.0) as u32 % 2 == 0 { old } else { new }, 255)
        }
        _ => (new, 255 - (ms - 2100).min(900) * 255 / 900),
    };
    let mut out = Frame::new(old.w.max(new.w), old.h.max(new.h));
    let (left, top) = ((out.w - from.w) / 2, out.h - from.h);
    for (i, p) in from.px.iter().enumerate() {
        let a = p >> 24;
        let mix = |shift: u32| {
            let c = p >> shift & 255;
            // Premultiplied, so white is the alpha itself.
            (c + a.saturating_sub(c) * white / 255) << shift
        };
        out.px[(top + i / from.w) * out.w + left + i % from.w] = a << 24 | mix(16) | mix(8) | mix(0);
    }
    out
}

fn mouse() -> POINT {
    unsafe {
        let mut at = zeroed();
        GetCursorPos(&mut at);
        at
    }
}

// ── Window messages ─────────────────────────────────────────────────

unsafe extern "system" fn host_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_TRAYICON => match (lp & 0xFFFF) as u32 {
                WM_RBUTTONUP | WM_CONTEXTMENU => tray_menu(hwnd, null_mut()),
                WM_LBUTTONDBLCLK => {
                    let pets = with_app(|a| a.party.iter().map(|w| w.hwnd).collect::<Vec<_>>()).unwrap_or_default();
                    pets.into_iter().for_each(|p| with_pet(p, |a, i| a.party[i].brain.cheer()));
                }
                _ => {}
            },
            WM_FETCHED => {
                let done = std::mem::take(&mut *DONE.lock().unwrap());
                for (name, result) in done {
                    if name == UPDATE {
                        with_app(|a| a.downloads.retain(|d| d != UPDATE));
                        match result {
                            Ok(_) => {
                                UPDATED.store(true, Ordering::Relaxed);
                                RESTART.store(true, Ordering::Relaxed);
                                DestroyWindow(hwnd);
                            }
                            Err(e) if e.is_empty() => {}
                            Err(e) => alert(&format!("The update did not work. {e}\n\nYou can also get it from github.com/Sudhanshu-Bharti/tagalong")),
                        }
                        continue;
                    }
                    if let Some(Some(answer)) = with_app(|a| a.fetched(&name, result)) {
                        let (Ok(text) | Err(text)) = answer;
                        if !dex::tell(&text) {
                            balloon(hwnd, &text);
                        }
                    }
                }
            }
            WM_TIMER if wp == UPDATE_TIMER => {
                SetTimer(hwnd, UPDATE_TIMER, NEXT_CHECK, None);
                std::thread::spawn(|| {
                    // The version before an update could not be deleted while it was closing.
                    std::env::current_exe().iter().for_each(|exe| update::clean_up(exe));
                    if let Ok(Some(update)) = update::check() {
                        *NEWER.lock().unwrap() = Some(update);
                        UPDATE_ALONE.store(true, Ordering::Relaxed);
                    }
                });
            }
            WM_DPICHANGED | WM_DISPLAYCHANGE => { with_app(|a| a.rescale()); }
            // Shutting down or signing out never sends WM_DESTROY.
            WM_ENDSESSION if wp != 0 => { with_app(|a| a.save_xp()); }
            WM_DESTROY => {
                with_app(|a| a.save_xp());
                remove_tray(hwnd);
                PostQuitMessage(0);
            }
            // Explorer restarted, or started after us, and its new taskbar knows nothing about us.
            _ if msg == RegisterWindowMessageW(w!("TaskbarCreated")) => {
                add_tray(hwnd);
                watch_taskbar();
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        0
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if with_app(|a| a.is_wild(hwnd)) == Some(true) {
            match msg {
                WM_TIMER => { with_app(|a| a.tick_wild()); }
                WM_LBUTTONUP => { with_app(|a| a.click_wild()); }
                WM_MOUSEMOVE => { with_app(|a| if a.hover.is_none_or(|h| h.0 != hwnd) {
                    a.hide_card();
                    a.hover = Some((hwnd, Instant::now()));
                    a.tick_wild();
                }); }
                WM_RBUTTONUP => encounter::wild_menu(GetWindow(hwnd, GW_OWNER)),
                WM_CLOSE => {}
                _ => return DefWindowProcW(hwnd, msg, wp, lp),
            }
            return 0;
        }
        match msg {
            WM_TIMER if wp == 1 => with_pet(hwnd, |_, _| {}),
            WM_LBUTTONDOWN => {
                with_pet(hwnd, |a, i| {
                    let (at, w) = (mouse(), &mut a.party[i]);
                    let (x, y) = w.corner();
                    if w.evolving.is_none() && !w.fighting {
                        w.grab = Some(Grab { from: at, offset: (at.x - x, at.y - y), moved: false });
                    }
                });
                SetCapture(hwnd);
            }
            WM_MOUSEMOVE => with_pet(hwnd, |a, i| match &mut a.party[i].grab {
                Some(g) => {
                    let at = mouse();
                    g.moved |= (at.x - g.from.x).abs().max((at.y - g.from.y).abs()) > 4;
                }
                None if a.hover.is_none_or(|h| h.0 != hwnd) => {
                    a.hide_card();
                    a.hover = Some((hwnd, Instant::now()));
                }
                None => {}
            }),
            WM_LBUTTONUP => {
                with_pet(hwnd, |a, i| {
                    match a.party[i].grab.take() {
                        Some(g) if !g.moved => a.party[i].brain.cheer(),
                        Some(_) => a.party[i].feel("Surprised", 15),
                        None => {}
                    }
                });
                ReleaseCapture();
            }
            WM_CAPTURECHANGED => with_pet(hwnd, |a, i| a.party[i].grab = None),
            WM_RBUTTONUP => tray_menu(GetWindow(hwnd, GW_OWNER), hwnd),
            WM_CLOSE => { DestroyWindow(GetWindow(hwnd, GW_OWNER)); }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        0
    }
}

// ── Tray icon ───────────────────────────────────────────────────────

unsafe fn add_tray(hwnd: HWND) {
    unsafe {
        let mut nid: NOTIFYICONDATAW = zeroed();
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_UID;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAYICON;
        nid.hIcon = pokeball_icon(SM_CXSMICON);
        for (i, c) in "tagalong".encode_utf16().enumerate() {
            nid.szTip[i] = c;
        }
        Shell_NotifyIconW(NIM_ADD, &nid);
    }
}

unsafe fn remove_tray(hwnd: HWND) {
    unsafe {
        let mut nid: NOTIFYICONDATAW = zeroed();
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_UID;
        Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

/// The program's own icon, as wide as `metric` says. Windows keeps and frees it.
pub fn pokeball_icon(metric: SYSTEM_METRICS_INDEX) -> HICON {
    unsafe {
        let size = GetSystemMetrics(metric);
        LoadImageW(GetModuleHandleW(null()), 1 as _, IMAGE_ICON, size, size, LR_SHARED)
    }
}

// ── Tray menu ───────────────────────────────────────────────────────

/// `clicked` is the pet that was right-clicked, or null for the tray icon.
unsafe fn tray_menu(host: HWND, clicked: HWND) {
    let (names, creative) = (sprite::names(), sprite::creative());
    let (out, clicked, updating) = with_app(|a| {
        a.hide_card();
        a.save_xp();
        let clicked = a.party.iter().find(|w| w.hwnd == clicked).map(|w| (w.name.clone(), w.mega_until.is_some()));
        (a.names_out(), clicked, a.downloads.iter().any(|d| d == UPDATE))
    }).unwrap_or_default();
    unsafe {
        let root = CreatePopupMenu();
        let newer = NEWER.lock().unwrap().clone();
        if let Some(update) = &newer {
            let label = if updating { "Updating\u{2026}".to_owned() } else { format!("Update to {}", update.tag) };
            AppendMenuW(root, MF_STRING | if updating { MF_GRAYED } else { 0 }, MENU_UPDATE, wide(&label).as_ptr());
            AppendMenuW(root, MF_SEPARATOR, 0, null());
        }
        let add_pet = |i: usize| {
            let name = &names[i];
            let mut flags = MF_STRING;
            if out.contains(name) {
                flags |= MF_CHECKED;
            }
            // The last pet has to stay, and a full party has no room.
            if out.len() == 1 && out.contains(name) || out.len() >= sprite::PARTY && !out.contains(name) {
                flags |= MF_GRAYED;
            }
            let star = if state::is_shiny(name) { "\u{2605} " } else { "" };
            let level = if creative { String::new() } else { format!(" Lv. {}", state::level(state::load_xp(name))) };
            let label = format!("{star}{}{level}", name.replace('&', "&&"));
            AppendMenuW(root, flags, MENU_PETS + i, wide(&label).as_ptr());
        };
        if let Some((name, is_mega)) = &clicked {
            let mega = state::mega(name);
            if let Some(mega) = &mega {
                let ready = creative || state::level(state::load_xp(name)) >= state::MEGA_LEVEL;
                let action = if mega.is_primal() { "Primal Reversion" } else { "Mega Evolve" };
                let label = match (is_mega, ready) {
                    (true, _) => "Change back".to_owned(),
                    (_, true) => action.to_owned(),
                    _ => format!("{action} (from Lv. {})", state::MEGA_LEVEL),
                };
                AppendMenuW(root, MF_STRING | if *is_mega || ready { 0 } else { MF_GRAYED }, MENU_MEGA, wide(&label).as_ptr());
            }
            if out.len() > 1 {
                AppendMenuW(root, MF_STRING, MENU_HOME, wide(&format!("Send {} home", name.replace('&', "&&"))).as_ptr());
            }
            if mega.is_some() || out.len() > 1 {
                AppendMenuW(root, MF_SEPARATOR, 0, null());
            }
        }
        // A long list belongs in the Pokédex; keep just the ones that are out.
        (0..names.len()).filter(|i| names.len() <= 8 || out.contains(&names[*i])).for_each(add_pet);
        let startup = starts_with_windows(RUN_KEY);
        AppendMenuW(root, MF_SEPARATOR, 0, null());
        AppendMenuW(root, MF_STRING, MENU_DEX, w!("Pok\u{00E9}dex\u{2026}"));
        AppendMenuW(root, MF_STRING | if creative { MF_CHECKED } else { 0 }, MENU_CREATIVE, w!("Creative mode"));
        AppendMenuW(root, MF_STRING, MENU_FOLDER, w!("Open pets folder"));
        AppendMenuW(root, MF_STRING | if startup { MF_CHECKED } else { 0 }, MENU_STARTUP, w!("Start with Windows"));
        AppendMenuW(root, MF_STRING, MENU_REPORT, w!("Report a problem\u{2026}"));
        AppendMenuW(root, MF_SEPARATOR, 0, null());
        AppendMenuW(root, MF_STRING, MENU_QUIT, w!("Quit"));

        let at = mouse();
        SetForegroundWindow(host);
        let picked = TrackPopupMenu(root, TPM_RETURNCMD | TPM_BOTTOMALIGN, at.x, at.y, 0, host, null()) as usize;
        DestroyMenu(root);

        match picked {
            0 => {}
            MENU_DEX => dex::show(host),
            // Starting again is the simplest way to change every pet, the Pokédex and all timers at once.
            MENU_CREATIVE => match sprite::set_creative(!creative, &out) {
                Ok(()) => {
                    THEN_DEX.store(!creative, Ordering::Relaxed);
                    RESTART.store(true, Ordering::Relaxed);
                    DestroyWindow(host);
                }
                Err(e) => alert(&format!("The mode could not be changed: {e}")),
            },
            MENU_FOLDER => {
                let dir = sprite::packs_dir();
                let _ = std::fs::create_dir_all(&dir);
                ShellExecuteW(host, w!("open"), wide(&dir.to_string_lossy()).as_ptr(), null(), null(), SW_SHOWNORMAL);
            }
            MENU_STARTUP => {
                if !start_with_windows(RUN_KEY, !startup) {
                    alert("Windows did not allow changing this setting.");
                }
            }
            MENU_UPDATE => { with_app(|a| a.install_update(false)); }
            MENU_REPORT => { ShellExecuteW(host, w!("open"), wide(&update::report_url()).as_ptr(), null(), null(), SW_SHOWNORMAL); }
            MENU_QUIT => { DestroyWindow(host); }
            MENU_HOME => toggle(&clicked.unwrap_or_default().0),
            MENU_MEGA => { with_app(|a| a.mega_evolve(&clicked.unwrap_or_default().0)); }
            n => toggle(&names[n - MENU_PETS]),
        }
    }
}

fn toggle(name: &str) {
    if let Some(Err(e)) = with_app(|a| a.toggle(name)) {
        alert(&e);
    }
}

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

fn startup_command() -> Vec<u16> {
    wide(&format!("\"{}\"", std::env::current_exe().unwrap_or_default().display()))
}

/// False when the entry points to a copy that has since been moved, so ticking it again repairs it.
unsafe fn starts_with_windows(key: PCWSTR) -> bool {
    let mut buf = [0u16; 1024];
    let mut len = size_of_val(&buf) as u32;
    let status = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key, w!("tagalong"), RRF_RT_REG_SZ, null_mut(), buf.as_mut_ptr().cast(), &mut len)
    };
    status == 0 && buf.starts_with(&startup_command())
}

unsafe fn start_with_windows(key: PCWSTR, on: bool) -> bool {
    let command = startup_command();
    unsafe {
        0 == if on {
            RegSetKeyValueW(HKEY_CURRENT_USER, key, w!("tagalong"), REG_SZ, command.as_ptr().cast(), size_of_val(&command[..]) as u32)
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key, w!("tagalong"))
        }
    }
}

// ── Hover card ──────────────────────────────────────────────────────

/// Long enough that a mouse passing over the pet on its way to the taskbar shows nothing.
const CARD_DELAY: u128 = 300;

fn card_size(name: &str, face: bool, dpi: i32) -> (i32, i32) {
    let (left, high) = face_size(face, dpi);
    (250 * dpi / 96 + left, high.max(if state::evolution(name).is_some() || state::mega(name).is_some() || !state::stones(name).is_empty() { 94 } else { 72 } * dpi / 96))
}

/// The room a face takes on the left of a card, and the height it needs. Whole screen pixels per art pixel.
fn face_size(face: bool, dpi: i32) -> (i32, i32) {
    let side = FACE as i32 * (2 * dpi / 96).max(1);
    if face { (side + 7 * dpi / 96, side + 14 * dpi / 96) } else { (0, 0) }
}

unsafe fn draw_face(dc: HDC, face: Option<Frame>, dpi: i32) {
    let Some(face) = face else { return };
    let (side, pad) = (FACE as i32 * (2 * dpi / 96).max(1), 7 * dpi / 96);
    unsafe {
        let mut info: BITMAPINFO = zeroed();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: FACE as i32, biHeight: -(FACE as i32), biPlanes: 1, biBitCount: 32, ..zeroed()
        };
        SetStretchBltMode(dc, COLORONCOLOR);
        StretchDIBits(dc, pad, pad, side, side, 0, 0, FACE as i32, FACE as i32, face.px.as_ptr().cast(), &info, DIB_RGB_COLORS, SRCCOPY);
    }
}

unsafe extern "system" fn card_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if msg != WM_PAINT {
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        let mut ps = zeroed();
        let dc = BeginPaint(hwnd, &mut ps);
        with_app(|a| {
            let hover = a.hover?;
            if let Some(wild) = a.wild.as_ref().filter(|w| w.me.hwnd == hover.0) {
                wild.draw_card(dc, GetDpiForWindow(hwnd) as i32);
                return Some(());
            }
            let i = a.party.iter().position(|w| w.hwnd == hover.0)?;
            let p = &a.party[i];
            draw_card(dc, GetDpiForWindow(hwnd) as i32, &p.name, p.title(), p.shiny, p.brain.xp, accent(&p.pet), sprite::face(&p.art_dir(), a.mood(i)));
            Some(())
        });
        EndPaint(hwnd, &ps);
        0
    }
}

unsafe fn draw_card(dc: HDC, dpi: i32, name: &str, title: &str, shiny: bool, xp: u32, accent: u32, face: Option<Frame>) {
    let s = |n: i32| n * dpi / 96;
    let (w, h) = card_size(name, face.is_some(), dpi);
    let (pad, right) = (face_size(face.is_some(), dpi).0 + s(14), w - s(14));
    let (got, need) = state::progress(xp);
    let fill = |left, top, right, bottom, color| unsafe { fill(dc, RECT { left, top, right, bottom }, color) };
    let write = |text: &str, right, top: i32, size: i32, weight, color, align| unsafe {
        write(dc, text, RECT { left: pad, top: s(top), right, bottom: s(top + size * 3 / 2) }, s(size), weight, color, align)
    };
    fill(0, 0, w, h, BACK);
    unsafe { draw_face(dc, face, dpi) };
    let star = if shiny { "\u{2605} " } else { "" };
    if sprite::creative() {
        write(&format!("{star}{title}"), right, 14, 16, FW_SEMIBOLD, TEXT, DT_LEFT);
        if let Some(species) = crate::wild::species(name) {
            write(&species.types.replace('/', " / "), right, 40, 13, FW_NORMAL, accent, DT_LEFT);
        }
        if let Some(mega) = state::mega(name) {
            let note = if title != name { "Right-click to change it back".to_owned() } else { format!("Right-click for {}", mega.title) };
            write(&note, right, 64, 12, FW_NORMAL, TEXT, DT_LEFT);
        }
        return;
    }
    write(&format!("{star}{title}"), right - s(62), 9, 16, FW_SEMIBOLD, TEXT, DT_LEFT);
    write(&format!("Lv. {}", state::level(xp)), right, 9, 16, FW_SEMIBOLD, accent, DT_RIGHT);
    fill(pad, s(39), right, s(45), PANEL);
    fill(pad, s(39), pad + (right - pad) * got as i32 / need as i32, s(45), accent);
    write(&format!("{got} / {need} XP"), right, 49, 12, FW_NORMAL, DIM, DT_LEFT);
    if let Some(species) = crate::wild::species(name) {
        write(species.types, right, 49, 12, FW_NORMAL, DIM, DT_RIGHT);
    }
    if let Some((into, at)) = state::evolution(name) {
        let when = if state::level(xp) >= at { "at the next level".to_owned() } else { format!("at Lv. {at}") };
        write(&format!("Evolves into {into} {when}"), right, 68, 12, FW_NORMAL, TEXT, DT_LEFT);
    } else if let Some(mega) = state::mega(name) {
        let note = if title != name {
            "Right-click to change it back".to_owned()
        } else if state::level(xp) >= state::MEGA_LEVEL {
            format!("Right-click for {}", mega.title)
        } else {
            format!("Can become {} at Lv. {}", mega.title, state::MEGA_LEVEL)
        };
        write(&note, right, 68, 12, FW_NORMAL, TEXT, DT_LEFT);
    } else if !state::stones(name).is_empty() {
        write("Evolves with a stone from your bag", right, 68, 12, FW_NORMAL, TEXT, DT_LEFT);
    }
}

/// The pet's most common vivid colour as a COLORREF, bright enough to read on the dark card.
fn accent(pet: &Pet) -> u32 {
    let mut seen = std::collections::HashMap::<[u32; 3], u32>::new();
    for p in &pet.anims[Pose::Idle as usize].frames[0].0.px {
        let c = [p >> 16 & 255, p >> 8 & 255, p & 255];
        *seen.entry(c).or_default() += c.iter().max().unwrap() - c.iter().min().unwrap();
    }
    let c = seen.into_iter().max_by_key(|(c, score)| (*score, *c)).map_or([255; 3], |(c, _)| c);
    let top = (*c.iter().max().unwrap()).max(1);
    // Scale up to full brightness, then mix in some white so dark blues stay readable.
    let [r, g, b] = c.map(|v| (v * 255 / top * 3 + 255) / 4);
    b << 16 | g << 8 | r
}

// ── Helpers ─────────────────────────────────────────────────────────

fn ground() -> (f32, f32) {
    unsafe {
        let (w, h) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let mut r: RECT = zeroed();
        let found = GetWindowRect(taskbar(), &mut r) != 0;
        let along_the_bottom = found && r.top > h / 2 && r.right - r.left > r.bottom - r.top;
        (w as f32, if along_the_bottom && r.top < h - 4 { r.top } else { h } as f32)
    }
}

unsafe fn taskbar() -> HWND { unsafe { FindWindowW(w!("Shell_TrayWnd"), null()) } }

unsafe fn watch_taskbar() {
    unsafe {
        let mut pid = 0;
        let thread = GetWindowThreadProcessId(taskbar(), &mut pid);
        if thread != 0 {
            SetWinEventHook(
                EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, null_mut(), Some(taskbar_moved),
                pid, thread, WINEVENT_OUTOFCONTEXT,
            );
        }
    }
}

unsafe extern "system" fn taskbar_moved(_: HWINEVENTHOOK, _: u32, hwnd: HWND, object: i32, _: i32, _: u32, _: u32) {
    if object == OBJID_WINDOW && hwnd == unsafe { taskbar() } {
        // Each pet has to notice right away that its floor moved.
        with_app(|a| {
            a.ground = ground();
            for i in 0..a.party.len() {
                unsafe { a.tick(i) };
            }
        });
    }
}

/// Nobody can see the pets right now.
unsafe fn out_of_sight() -> bool {
    let mut state = 0;
    unsafe { SHQueryUserNotificationState(&mut state) };
    // Not present: locked, or showing a screen saver.
    matches!(state, QUNS_NOT_PRESENT | QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE)
}

unsafe fn scale(hwnd: HWND) -> usize {
    (unsafe { GetDpiForWindow(hwnd) } as usize * 2 / 96).max(1)
}

pub fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }

fn alert(text: &str) {
    unsafe { MessageBoxW(null_mut(), wide(text).as_ptr(), w!("tagalong"), MB_OK | MB_ICONWARNING) };
}

fn balloon(hwnd: HWND, text: &str) {
    unsafe {
        let mut nid: NOTIFYICONDATAW = zeroed();
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_UID;
        nid.uFlags = NIF_INFO;
        nid.dwInfoFlags = NIIF_INFO | NIIF_NOSOUND | NIIF_RESPECT_QUIET_TIME;
        for (i, c) in text.encode_utf16().take(255).enumerate() {
            nid.szInfo[i] = c;
        }
        for (i, c) in "tagalong".encode_utf16().enumerate() {
            nid.szInfoTitle[i] = c;
        }
        Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

// Colours are 0xBBGGRR.
pub const BACK: u32 = 0x2a2420;
pub const PANEL: u32 = 0x4a423c;
pub const TEXT: u32 = 0xf5f2f0;
pub const DIM: u32 = 0xb8b0a8;
pub const ACCENT: u32 = 0x50c8ff;

pub unsafe fn fill(dc: HDC, r: RECT, color: u32) {
    unsafe {
        let brush = CreateSolidBrush(color);
        FillRect(dc, &r, brush);
        DeleteObject(brush);
    }
}

pub unsafe fn new_font(size: i32, weight: u32) -> HFONT {
    unsafe {
        CreateFontW(-size, 0, 0, 0, weight as i32, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0, CLEARTYPE_QUALITY as u32, 0, w!("Segoe UI"))
    }
}

/// One line of text, centred from top to bottom and cut off with dots if it is too long.
pub unsafe fn write(dc: HDC, text: &str, mut r: RECT, size: i32, weight: u32, color: u32, align: DRAW_TEXT_FORMAT) {
    unsafe {
        let font = new_font(size, weight);
        let old = SelectObject(dc, font);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, color);
        DrawTextW(dc, wide(text).as_ptr(), -1, &mut r, align | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
        SelectObject(dc, old);
        DeleteObject(font);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_bar_shows_progress_to_the_next_level() {
        // Level 6 at 55 / 110 XP: the bar is half full.
        let (w, h) = card_size("Charmander", false, 96);
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let (bitmap, bits) = canvas(dc, w, h);
            draw_card(dc, 96, "Charmander", "Charmander", false, 305, 0x3070f0, None);
            GdiFlush();
            let row = std::slice::from_raw_parts(bits.add((w * 42) as usize), w as usize);
            assert_eq!(row.iter().filter(|p| **p & 0xffffff == 0xf07030).count() as i32, (w - 28) / 2);
            DeleteDC(dc);
            DeleteObject(bitmap);
        }
    }

    #[test]
    fn it_turns_to_the_side_the_mouse_is_on() {
        assert_eq!([-900.0, -100.0, 0.0, 100.0, 900.0].map(|dx| look(dx, 100.0)), [1, 2, 0, 3, 4]);
    }

    #[test]
    fn evolving_goes_from_the_old_look_to_the_new_one() {
        let one = |w, h, c| Frame { w, h, px: vec![c; w * h] };
        let (old, new) = (one(2, 2, 0xff10_2030), one(4, 6, 0xff40_5060));
        let at = |ms| evolve_frame(&old, &new, ms);
        assert_eq!((at(0).w, at(0).h), (4, 6));
        // The small old form stands in the middle of the bottom edge.
        assert_eq!(at(0).px[4 * 4..5 * 4], [0, 0xff10_2030, 0xff10_2030, 0]);
        assert_eq!(at(0).px[0], 0);
        assert!(at(800).px.iter().all(|p| [0, 0xffff_ffff].contains(p)));
        assert_eq!(at(EVOLVE_MS).px, new.px);
    }

    #[test]
    fn start_with_windows_can_be_turned_on_and_off() {
        let key = w!("Software\\tagalong_test");
        unsafe {
            assert!(!starts_with_windows(key));
            assert!(start_with_windows(key, true) && starts_with_windows(key));
            assert!(start_with_windows(key, false) && !starts_with_windows(key));
            RegDeleteTreeW(HKEY_CURRENT_USER, key);
        }
    }
}

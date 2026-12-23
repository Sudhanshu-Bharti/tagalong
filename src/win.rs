//! Windows: a small layered window per pet, and a hidden host window that owns the tray icon.
//! The compositor blends the pets, clicks on their transparent pixels fall through,
//! and they never take focus. Between ticks the thread is asleep.

use crate::{brain::{Brain, Event, Pose}, sprite::{self, Frame, Pet}, state};
use std::{cell::RefCell, mem::{size_of, zeroed}, ptr::{null, null_mut}, sync::Mutex, time::Instant};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{LibraryLoader::GetModuleHandleW, Registry::*, Threading::*},
        UI::{Accessibility::*, HiDpi::*, Shell::*, WindowsAndMessaging::*},
    },
    core::PCWSTR,
    w,
};

#[link(name = "user32")]
unsafe extern "system" {
    fn SetFocus(hwnd: HWND) -> HWND;
    fn EnableWindow(hwnd: HWND, enable: i32) -> i32;
    fn SetCapture(hwnd: HWND) -> HWND;
    fn ReleaseCapture() -> i32;
}

struct App {
    host: HWND,
    party: Vec<Walker>,
    last_check: Option<Instant>,
    ground: (f32, f32),
    hidden: bool,
    fetch_dlg: HWND,
    /// Being downloaded, and whether the fetch dialog asked for it.
    downloads: Vec<(String, bool)>,
    card: HWND,
    /// The pet under the mouse, and since when.
    hover: Option<(HWND, Instant)>,
    /// What the card says now, to repaint only when that changes.
    carded: Option<(String, u32)>,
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
    shown: Option<((usize, usize), i32, i32)>,
    grab: Option<Grab>,
    evolving: Option<Evolving>,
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
    into: String,
    pet: Pet,
}

thread_local!(static APP: RefCell<Option<App>> = const { RefCell::new(None) });

/// Finished downloads, left here by their threads for the window thread to pick up.
static DONE: Mutex<Vec<(String, Result<String, String>)>> = Mutex::new(Vec::new());

const FALLBACK: &str = "Pikachu";
const MENU_FOLDER: usize = 1;
const MENU_QUIT: usize = 2;
const MENU_FETCH: usize = 3;
const MENU_HOME: usize = 4;
const MENU_STARTUP: usize = 5;
const MENU_PETS: usize = 100;

const WM_TRAYICON: u32 = WM_USER + 1;
const WM_FETCHED: u32 = WM_USER + 2;
const TRAY_UID: u32 = 1;

// Fetch-dialog child control IDs.
const IDC_EDIT: u16 = 200;
const IDC_FETCH: u16 = 201;
const IDC_STATUS: u16 = 202;
const IDC_LIST: u16 = 203;
const TIMER_CLOSE_DLG: usize = 99;

pub fn run(names: &[String]) {
    unsafe {
        // A second copy would fight the first over the saved XP.
        if !FindWindowW(w!("tagalong_host"), null()).is_null() {
            return;
        }
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let eco = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            StateMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        };
        SetProcessInformation(
            GetCurrentProcess(), ProcessPowerThrottling, (&raw const eco).cast(), size_of_val(&eco) as u32,
        );

        let inst = GetModuleHandleW(null());
        let register = |name, proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT, cursor, background, style| {
            RegisterClassW(&WNDCLASSW {
                style,
                lpfnWndProc: Some(proc),
                hInstance: inst,
                hCursor: LoadCursorW(null_mut(), cursor),
                hbrBackground: background,
                lpszClassName: name,
                ..zeroed()
            });
        };
        register(w!("tagalong_host"), host_wndproc, IDC_ARROW, null_mut(), 0);
        register(w!("tagalong"), wndproc, IDC_HAND, null_mut(), 0);
        register(w!("tagalong_fetch"), fetch_wndproc, IDC_ARROW, (COLOR_BTNFACE + 1) as _, 0);
        register(w!("tagalong_card"), card_wndproc, IDC_ARROW, null_mut(), CS_HREDRAW | CS_VREDRAW);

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
            fetch_dlg: null_mut(),
            downloads: Vec::new(),
            card,
            hover: None,
            carded: None,
        };
        for name in names {
            let _ = app.add(name);
        }
        if app.party.is_empty() && app.add(FALLBACK).is_err() {
            if let Err(e) = crate::fetch::fetch(FALLBACK, None).and_then(|name| app.add(&name)) {
                return alert(&format!("No pets installed.\n\nRun: tagalong fetch pikachu\n\n{e}"));
            }
        }
        APP.set(Some(app));

        add_tray(host, pokeball_icon());
        watch_taskbar();

        let mut msg = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            // Let the fetch dialog handle Tab/Enter when it is open. Look it up first: the
            // dialog's own handlers need the app, so it must not be borrowed while they run.
            let dlg = with_app(|a| a.fetch_dlg).unwrap_or(null_mut());
            if dlg.is_null() || IsDialogMessageW(dlg, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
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
            if self.last_check.is_none_or(|t| t.elapsed().as_millis() >= 900) {
                self.last_check = Some(Instant::now());
                self.ground = ground();
                let busy = full_screen_app();
                if busy != self.hidden {
                    self.hidden = busy;
                    for w in &self.party {
                        ShowWindow(w.hwnd, if busy { SW_HIDE } else { SW_SHOWNOACTIVATE });
                    }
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
                let old = self.party[i].finish_evolving();
                self.save_party();
                balloon(self.host, &format!("{old} evolved into {}!", self.party[i].name));
            }
            self.greet(i);
            self.party[i].paint();
            if self.hover.is_some_and(|h| h.0 == hwnd) {
                self.update_card(i);
            }
            let w = &self.party[i];
            let wait = if w.evolving.is_some() || w.grab.as_ref().is_some_and(|g| g.moved) { 16 } else { w.brain.wait(&w.pet, self.ground.1) };
            SetTimer(hwnd, 1, if self.hover.is_some_and(|h| h.0 == hwnd) { wait.min(100) } else { wait }, None);
        }
    }

    fn greet(&mut self, i: usize) {
        for j in (0..self.party.len()).filter(|j| *j != i) {
            let [a, b] = self.party.get_disjoint_mut([i, j]).expect("two different pets");
            let busy = |w: &Walker| w.grab.is_some() || w.evolving.is_some();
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
            if at.x < x || at.x >= x + w || at.y < top || at.y >= floor || p.grab.is_some() || p.evolving.is_some() {
                return self.hide_card();
            }
            p.brain.stay();
            if since.elapsed().as_millis() < CARD_DELAY {
                return;
            }
            let dpi = GetDpiForWindow(p.hwnd) as i32;
            let (cw, ch) = card_size(&p.name, dpi);
            // Sit just above the head; the box is taller to fit every emote.
            let idle = p.still();
            let head = idle.px.iter().position(|p| *p != 0).unwrap_or(0) / idle.w;
            let cx = (x + w / 2 - cw / 2).clamp(0, (self.ground.0 as i32 - cw).max(0));
            let cy = (top + head as i32 - ch - 8 * dpi / 96).max(0);
            SetWindowPos(self.card, HWND_TOPMOST, cx, cy, cw, ch, SWP_NOACTIVATE);
            let now = Some((p.name.clone(), p.brain.xp));
            if self.carded != now {
                self.carded = now;
                InvalidateRect(self.card, null(), FALSE);
            }
            ShowWindow(self.card, SW_SHOWNOACTIVATE);
        }
    }

    fn hide_card(&mut self) {
        if self.hover.take().is_some() {
            unsafe { ShowWindow(self.card, SW_HIDE) };
        }
    }

    fn is_out(&self, name: &str) -> bool {
        self.party.iter().any(|w| w.name == name || w.evolving.as_ref().is_some_and(|e| e.into == name))
    }

    fn save_party(&self) {
        sprite::save(&self.party.iter().map(|w| w.name.clone()).collect::<Vec<_>>());
    }

    fn save_xp(&self) {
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
        let w = unsafe { Walker::new(self.host, name, self.ground)? };
        unsafe {
            if !self.hidden {
                ShowWindow(w.hwnd, SW_SHOWNOACTIVATE);
            }
            SetTimer(w.hwnd, 1, 16, None);
        }
        self.party.push(w);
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
            unsafe {
                DestroyWindow(w.hwnd);
                DeleteDC(w.dc);
                DeleteObject(w.bitmap);
            }
        }
    }

    /// The display's scaling changed.
    fn rescale(&mut self) {
        self.ground = ground();
        let scale = unsafe { scale(self.host) };
        for w in &mut self.party {
            if w.brain.scale == scale as f32 {
                continue;
            }
            if w.evolving.is_some() {
                w.finish_evolving();
            }
            if let Ok(pet) = sprite::load(&w.name, scale) {
                w.wear(pet, scale);
            }
        }
        self.save_party();
    }

    fn handle_event(&mut self, i: usize, event: Event) {
        let w = &self.party[i];
        let (level, into) = match event {
            Event::None => return,
            Event::LevelUp(level) => (level, None),
            Event::Evolve { level, into } => (level, Some(into)),
        };
        w.brain.save();
        // With its evolved form already walking around, it waits.
        if let Some(into) = into.filter(|into| w.evolving.is_none() && !self.is_out(into))
            && self.has_form(into, w.shiny)
            && self.start_evolving(i, into)
        {
            return;
        }
        balloon(self.host, &format!("{} grew to Lv. {level}!", self.party[i].name));
        // Have the next form ready a level early, so evolving never has to wait for a download.
        if let Some((into, at)) = state::evolution(&self.party[i].name)
            && level + 1 >= at
            && !self.has_form(into, self.party[i].shiny)
        {
            self.download(into, Some(self.party[i].shiny), false);
        }
    }

    /// Installed, and shiny if it has to be.
    fn has_form(&self, name: &str, shiny: bool) -> bool {
        sprite::names().iter().any(|n| n == name) && (!shiny || state::is_shiny(name))
    }

    fn start_evolving(&mut self, i: usize, into: &str) -> bool {
        let Ok(pet) = sprite::load(into, self.party[i].brain.scale as usize) else { return false };
        let w = &mut self.party[i];
        unsafe { w.make_canvas(w.pet.w.max(pet.w), w.pet.h.max(pet.h)) };
        w.evolving = Some(Evolving { since: Instant::now(), into: into.to_owned(), pet });
        true
    }

    fn download(&mut self, name: &str, shiny: Option<bool>, asked: bool) {
        if let Some(d) = self.downloads.iter_mut().find(|d| d.0 == name) {
            d.1 |= asked;
            return;
        }
        self.downloads.push((name.to_owned(), asked));
        let (name, host) = (name.to_owned(), self.host as usize);
        std::thread::spawn(move || {
            let result = crate::fetch::fetch(&name, shiny);
            DONE.lock().unwrap().push((name, result));
            unsafe { PostMessageW(host as HWND, WM_FETCHED, 0, 0) };
        });
    }

    /// Returns what to tell the fetch dialog, if it asked for this one.
    fn fetched(&mut self, name: &str, result: Result<String, String>) -> Option<Result<String, String>> {
        let at = self.downloads.iter().position(|d| d.0 == name)?;
        let (_, asked) = self.downloads.remove(at);
        // No shiny art for the next form: it evolves into the normal colours.
        let usable = sprite::names().iter().any(|n| n == name);
        let ready = self.party.iter().position(|w| {
            w.evolving.is_none()
                && state::evolution(&w.name).is_some_and(|(into, at)| into == name && state::level(w.brain.xp) >= at)
        });
        if let Some(i) = ready
            && usable
            && !asked
            && !self.is_out(name)
        {
            self.start_evolving(i, name);
        }
        asked.then(|| result.and_then(|name| self.join(&name)))
    }

    /// A pet picked in the fetch dialog.
    fn join(&mut self, name: &str) -> Result<String, String> {
        self.add(name)?;
        self.save_party();
        Ok(format!("{}{name} joined your party!", if state::is_shiny(name) { "\u{2605} Shiny! " } else { "" }))
    }
}

impl Walker {
    unsafe fn new(host: HWND, name: &str, (screen, floor): (f32, f32)) -> Result<Self, String> {
        unsafe {
            let scale = scale(host);
            let pet = sprite::load(name, scale)?;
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
                brain: Brain::new(name, seed, scale as f32, screen - pet.w as f32, floor, pet.emotes.len()),
                pet,
                dc: CreateCompatibleDC(null_mut()),
                bitmap: null_mut(),
                bits: null_mut(),
                last_tick: Instant::now(),
                shown: None,
                grab: None,
                evolving: None,
            };
            w.make_canvas(w.pet.w, w.pet.h);
            Ok(w)
        }
    }

    /// Top left of the pet's box on screen.
    fn corner(&self) -> (i32, i32) {
        (self.brain.x as i32, self.brain.y as i32 - self.pet.h as i32)
    }

    fn centre(&self) -> f32 {
        self.brain.x + self.pet.w as f32 / 2.0
    }

    /// How it looks standing still.
    fn still(&self) -> &Frame {
        &self.pet.anims[Pose::Idle as usize].frames[0].0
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
        if self.evolving.is_some() {
            self.brain.stay();
        }
        self.brain.step(dt, width, floor)
    }

    unsafe fn paint(&mut self) {
        if let Some(e) = &self.evolving {
            let f = evolve_frame(self.still(), &e.pet.anims[Pose::Idle as usize].frames[0].0, e.since.elapsed().as_millis() as u32);
            let (x, y) = (self.centre() as i32 - f.w as i32 / 2, self.brain.y as i32 - f.h as i32);
            unsafe { self.show(&f.px, f.w, f.h, x, y) };
            return;
        }
        let frame = self.brain.frame(&self.pet);
        let pose_key = if self.brain.pose == Pose::Emote { 4 + self.brain.emote_idx() } else { self.brain.pose as usize };
        let (x, y) = self.corner();
        let new = Some(((pose_key, frame), x, y));
        if self.shown == new {
            return;
        }
        unsafe {
            if self.shown.is_some_and(|s| s.0 == (pose_key, frame)) {
                UpdateLayeredWindow(self.hwnd, null_mut(), &POINT { x, y }, null(), null_mut(), null(), 0, null(), 0);
            } else {
                self.show(self.brain.frame_pixels(&self.pet), self.pet.w, self.pet.h, x, y);
            }
        }
        self.shown = new;
    }

    /// `px` must be the size the canvas was made for.
    unsafe fn show(&self, px: &[u32], w: usize, h: usize, x: i32, y: i32) {
        unsafe {
            self.bits.copy_from_nonoverlapping(px.as_ptr(), px.len());
            let size = SIZE { cx: w as i32, cy: h as i32 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(
                self.hwnd, null_mut(), &POINT { x, y }, &size, self.dc, &POINT { x: 0, y: 0 }, 0, &blend, ULW_ALPHA,
            );
        }
    }

    unsafe fn make_canvas(&mut self, w: usize, h: usize) {
        unsafe {
            let (bitmap, bits) = canvas(self.dc, w as i32, h as i32);
            DeleteObject(self.bitmap);
            (self.bitmap, self.bits, self.shown) = (bitmap, bits, None);
        }
    }

    fn wear(&mut self, pet: Pet, scale: usize) {
        self.brain.x += (self.pet.w as f32 - pet.w as f32) / 2.0;
        self.brain.scale = scale as f32;
        self.brain.set_emotes(pet.emotes.len());
        self.pet = pet;
        unsafe { self.make_canvas(self.pet.w, self.pet.h) };
    }

    /// Returns the old name.
    fn finish_evolving(&mut self) -> String {
        let Some(e) = self.evolving.take() else { return self.name.clone() };
        state::carry_xp(self.brain.xp, &e.into);
        self.brain.set_name(&e.into);
        self.shiny = state::is_shiny(&e.into);
        self.wear(e.pet, self.brain.scale as usize);
        self.brain.cheer();
        std::mem::replace(&mut self.name, e.into)
    }
}

/// A top-down 32-bit bitmap, selected into `dc`.
unsafe fn canvas(dc: HDC, w: i32, h: i32) -> (HBITMAP, *mut u32) {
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
                    if let Some(Some(answer)) = with_app(|a| a.fetched(&name, result)) {
                        tell_dialog(answer);
                    }
                }
            }
            WM_DPICHANGED | WM_DISPLAYCHANGE => { with_app(|a| a.rescale()); }
            // Shutting down or signing out never sends WM_DESTROY.
            WM_ENDSESSION if wp != 0 => { with_app(|a| a.save_xp()); }
            WM_DESTROY => {
                with_app(|a| a.save_xp());
                remove_tray(hwnd);
                PostQuitMessage(0);
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        0
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_TIMER if wp == 1 => with_pet(hwnd, |_, _| {}),
            WM_LBUTTONDOWN => {
                with_pet(hwnd, |a, i| {
                    let (at, w) = (mouse(), &mut a.party[i]);
                    let (x, y) = w.corner();
                    if w.evolving.is_none() {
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
                    if a.party[i].grab.take().is_some_and(|g| !g.moved) {
                        let event = a.party[i].brain.poke();
                        a.handle_event(i, event);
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

unsafe fn add_tray(hwnd: HWND, icon: HICON) {
    unsafe {
        let mut nid: NOTIFYICONDATAW = zeroed();
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_UID;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAYICON;
        nid.hIcon = icon;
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

/// 16×16 Pokéball icon for the system tray.
fn pokeball_icon() -> HICON {
    let s: usize = 16;
    let mut xor = vec![0u8; s * s * 4]; // BGRA
    for y in 0..s {
        for x in 0..s {
            let (dx, dy) = (x as f32 - 7.5, y as f32 - 7.5);
            if dx * dx + dy * dy > 56.0 { continue; }
            let i = (y * s + x) * 4;
            let (b, g, r) = if (7..=8).contains(&y) {
                if (6..10).contains(&x) { (255u8, 255, 255) } else { (30, 30, 30) }
            } else if y < 7 {
                (40, 40, 220)
            } else {
                (235, 235, 235)
            };
            xor[i] = b; xor[i + 1] = g; xor[i + 2] = r; xor[i + 3] = 255;
        }
    }
    let and_mask = vec![0u8; s * 2]; // 2 bytes per row, 16 rows
    unsafe { CreateIcon(GetModuleHandleW(null()), s as i32, s as i32, 1, 32, and_mask.as_ptr(), xor.as_ptr()) }
}

// ── Tray menu ───────────────────────────────────────────────────────

/// `clicked` is the pet that was right-clicked, or null for the tray icon.
unsafe fn tray_menu(host: HWND, clicked: HWND) {
    let names = sprite::names();
    let (out, clicked) = with_app(|a| {
        a.hide_card();
        a.save_xp();
        let clicked = a.party.iter().find(|w| w.hwnd == clicked).map(|w| w.name.clone());
        (a.party.iter().map(|w| w.name.clone()).collect::<Vec<_>>(), clicked)
    }).unwrap_or_default();
    unsafe {
        let root = CreatePopupMenu();
        let add_pet = |menu, i: usize| {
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
            let label = format!("{star}{} Lv. {}", name.replace('&', "&&"), state::level(state::load_xp(name)));
            AppendMenuW(menu, flags, MENU_PETS + i, wide(&label).as_ptr());
        };
        if let Some(name) = clicked.as_ref().filter(|_| out.len() > 1) {
            AppendMenuW(root, MF_STRING, MENU_HOME, wide(&format!("Send {} home", name.replace('&', "&&"))).as_ptr());
            AppendMenuW(root, MF_SEPARATOR, 0, null());
        }
        if names.len() > 8 {
            // Who is out stays in view; everyone is under their letter.
            (0..names.len()).filter(|i| out.contains(&names[*i])).for_each(|i| add_pet(root, i));
            AppendMenuW(root, MF_SEPARATOR, 0, null());
            let mut group = (String::new(), null_mut());
            for (i, name) in names.iter().enumerate() {
                let letter: String = name.chars().take(1).flat_map(char::to_uppercase).collect();
                if group.0 != letter {
                    group = (letter, CreatePopupMenu());
                    AppendMenuW(root, MF_POPUP, group.1 as usize, wide(&group.0).as_ptr());
                }
                add_pet(group.1, i);
            }
        } else {
            (0..names.len()).for_each(|i| add_pet(root, i));
        }
        let startup = starts_with_windows(RUN_KEY);
        AppendMenuW(root, MF_SEPARATOR, 0, null());
        AppendMenuW(root, MF_STRING, MENU_FETCH, w!("Fetch Pok\u{00E9}mon\u{2026}"));
        AppendMenuW(root, MF_STRING, MENU_FOLDER, w!("Open pets folder"));
        AppendMenuW(root, MF_STRING | if startup { MF_CHECKED } else { 0 }, MENU_STARTUP, w!("Start with Windows"));
        AppendMenuW(root, MF_SEPARATOR, 0, null());
        AppendMenuW(root, MF_STRING, MENU_QUIT, w!("Quit"));

        let at = mouse();
        SetForegroundWindow(host);
        let picked = TrackPopupMenu(root, TPM_RETURNCMD | TPM_BOTTOMALIGN, at.x, at.y, 0, host, null()) as usize;
        DestroyMenu(root);

        match picked {
            0 => {}
            MENU_FETCH => show_fetch_dialog(host),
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
            MENU_QUIT => { DestroyWindow(host); }
            MENU_HOME => toggle(&clicked.unwrap_or_default()),
            n => toggle(&names[n - MENU_PETS]),
        }
    }
}

/// Bring a pet out, or send it home.
fn toggle(name: &str) {
    let result = with_app(|a| {
        let result = if a.is_out(name) { a.send_home(name); Ok(()) } else { a.add(name) };
        a.save_party();
        result
    });
    if let Some(Err(e)) = result {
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

fn card_size(name: &str, dpi: i32) -> (i32, i32) {
    (250 * dpi / 96, if state::evolution(name).is_some() { 94 } else { 72 } * dpi / 96)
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
            let p = a.party.iter().find(|w| w.hwnd == hover.0)?;
            draw_card(dc, GetDpiForWindow(hwnd) as i32, &p.name, p.shiny, p.brain.xp, accent(&p.pet));
            Some(())
        });
        EndPaint(hwnd, &ps);
        0
    }
}

unsafe fn draw_card(dc: HDC, dpi: i32, name: &str, shiny: bool, xp: u32, accent: u32) {
    let s = |n: i32| n * dpi / 96;
    let (w, h) = card_size(name, dpi);
    let (pad, right) = (s(14), w - s(14));
    let (got, need) = state::progress(xp);
    let fill = |l, t, r, b, color| unsafe {
        let brush = CreateSolidBrush(color);
        FillRect(dc, &RECT { left: l, top: t, right: r, bottom: b }, brush);
        DeleteObject(brush);
    };
    let write = |text: &str, right: i32, top: i32, size: i32, weight: u32, color, align| unsafe {
        let font = CreateFontW(
            -s(size), 0, 0, 0, weight as i32, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0, CLEARTYPE_QUALITY as u32, 0, w!("Segoe UI"),
        );
        let old = SelectObject(dc, font);
        SetTextColor(dc, color);
        let mut r = RECT { left: pad, top: s(top), right, bottom: s(top + size * 3 / 2) };
        DrawTextW(dc, wide(text).as_ptr(), -1, &mut r, align | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
        SelectObject(dc, old);
        DeleteObject(font);
    };
    const TEXT: u32 = 0xf5f2f0;
    const DIM: u32 = 0xb8b0a8;
    unsafe { SetBkMode(dc, TRANSPARENT as i32) };
    fill(0, 0, w, h, 0x2a2420);
    let star = if shiny { "\u{2605} " } else { "" };
    write(&format!("{star}{name}"), right - s(62), 9, 16, FW_SEMIBOLD, TEXT, DT_LEFT);
    write(&format!("Lv. {}", state::level(xp)), right, 9, 16, FW_SEMIBOLD, accent, DT_RIGHT);
    fill(pad, s(39), right, s(45), 0x4a423c);
    fill(pad, s(39), pad + (right - pad) * got as i32 / need as i32, s(45), accent);
    write(&format!("{got} / {need} XP"), right, 49, 12, FW_NORMAL, DIM, DT_LEFT);
    if let Some((into, at)) = state::evolution(name) {
        let when = if state::level(xp) >= at { "at the next level".to_owned() } else { format!("at Lv. {at}") };
        write(&format!("Evolves into {into} {when}"), right, 68, 12, FW_NORMAL, TEXT, DT_LEFT);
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

// ── Fetch dialog ────────────────────────────────────────────────────

const LBS_NOTIFY: u32 = 0x0001;
const LB_RESETCONTENT: u32 = 0x0184;
const LB_ADDSTRING: u32 = 0x0180;
const LB_GETCURSEL: u32 = 0x0188;
const LB_GETTEXT: u32 = 0x0189;
const LB_SETCURSEL: u32 = 0x0186;
const LBN_DBLCLK: u16 = 2;
const EN_CHANGE: u16 = 0x0300;

unsafe fn show_fetch_dialog(owner: HWND) {
    let already = with_app(|a| a.fetch_dlg).unwrap_or(null_mut());
    if !already.is_null() {
        unsafe { SetForegroundWindow(already); }
        return;
    }

    unsafe {
        let inst = GetModuleHandleW(null());
        let (dw, dh) = (380, 420);
        let sx = GetSystemMetrics(SM_CXSCREEN);
        let sy = GetSystemMetrics(SM_CYSCREEN);
        let dlg = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("tagalong_fetch"), w!("Fetch Pok\u{00E9}mon"),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
            sx - dw - 12, sy - dh - 60, dw, dh,
            owner, null_mut(), inst, null(),
        );
        let font = GetStockObject(DEFAULT_GUI_FONT);
        let child = |cls, text, style: u32, x, y, w, h, id| {
            let c = CreateWindowExW(
                0, cls, text, WS_CHILD | WS_VISIBLE | style,
                x, y, w, h, dlg, id as _, inst, null(),
            );
            SendMessageW(c, WM_SETFONT, font as _, 1);
            c
        };
        child(w!("STATIC"), w!("Search:"), 0, 12, 14, 50, 20, 0);
        child(w!("EDIT"), w!(""), WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32,
              65, 11, 220, 24, IDC_EDIT as _);
        child(w!("BUTTON"), w!("Fetch"), WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
              293, 10, 60, 26, IDC_FETCH as _);
        child(w!("LISTBOX"), w!(""),
              WS_BORDER | WS_TABSTOP | WS_VSCROLL | LBS_NOTIFY,
              12, 44, 341, 310, IDC_LIST as _);
        child(w!("STATIC"), w!("Type to search all 1025 Pok\u{00E9}mon."), 0,
              12, 360, 341, 20, IDC_STATUS as _);

        populate_list(dlg, "");
        SetFocus(GetDlgItem(dlg, IDC_EDIT as i32));
        with_app(|a| a.fetch_dlg = dlg);
    }
}

unsafe fn populate_list(dlg: HWND, query: &str) {
    unsafe {
        let list = GetDlgItem(dlg, IDC_LIST as i32);
        let status = GetDlgItem(dlg, IDC_STATUS as i32);
        SendMessageW(list, LB_RESETCONTENT, 0, 0);
        let installed = sprite::names();
        let results = crate::pokedex::search(query);
        let count = results.len();
        for (id, name) in &results {
            let mark = if installed.iter().any(|n| n == name) { "\u{2713} " } else { "" };
            let label = wide(&format!("{mark}#{id:04}  {name}"));
            SendMessageW(list, LB_ADDSTRING, 0, label.as_ptr() as _);
        }
        if !results.is_empty() {
            SendMessageW(list, LB_SETCURSEL, 0, 0);
        }
        let msg = if query.is_empty() {
            format!("{count} Pok\u{00e9}mon \u{00b7} \u{2713} = installed \u{00b7} double-click to fetch")
        } else {
            format!("{count} match{} for \"{query}\"", if count == 1 { "" } else { "es" })
        };
        SetWindowTextW(status, wide(&msg).as_ptr());
    }
}

unsafe extern "system" fn fetch_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_COMMAND if loword(wp) == IDC_FETCH && hiword(wp) == BN_CLICKED as u16 => {
                do_fetch(hwnd);
            }
            WM_COMMAND if loword(wp) == IDC_EDIT && hiword(wp) == EN_CHANGE => {
                let edit = GetDlgItem(hwnd, IDC_EDIT as i32);
                let mut buf = [0u16; 128];
                let len = GetWindowTextW(edit, buf.as_mut_ptr(), 128);
                let q = String::from_utf16_lossy(&buf[..len as usize]);
                populate_list(hwnd, q.trim());
            }
            WM_COMMAND if loword(wp) == IDC_LIST && hiword(wp) == LBN_DBLCLK => {
                do_fetch(hwnd);
            }
            WM_TIMER if wp == TIMER_CLOSE_DLG => {
                KillTimer(hwnd, TIMER_CLOSE_DLG);
                DestroyWindow(hwnd);
            }
            WM_CLOSE | WM_DESTROY => {
                with_app(|a| a.fetch_dlg = null_mut());
                if msg == WM_CLOSE { DestroyWindow(hwnd); }
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        0
    }
}

unsafe fn do_fetch(hwnd: HWND) {
    unsafe {
        let edit = GetDlgItem(hwnd, IDC_EDIT as i32);
        let list = GetDlgItem(hwnd, IDC_LIST as i32);
        let status = GetDlgItem(hwnd, IDC_STATUS as i32);
        let btn = GetDlgItem(hwnd, IDC_FETCH as i32);

        // Prefer the selected list item; fall back to the edit text.
        let query = {
            let sel = SendMessageW(list, LB_GETCURSEL, 0, 0);
            if sel >= 0 {
                let mut buf = [0u16; 256];
                SendMessageW(list, LB_GETTEXT, sel as _, buf.as_mut_ptr() as _);
                let s = String::from_utf16_lossy(&buf);
                // Strip "✓ #0025  " or "#0025  " prefix → just the name.
                let s = s.trim_matches('\0');
                s.split("  ").last().unwrap_or("").trim().to_owned()
            } else {
                let mut buf = [0u16; 128];
                let len = GetWindowTextW(edit, buf.as_mut_ptr(), 128);
                String::from_utf16_lossy(&buf[..len as usize]).trim().to_owned()
            }
        };
        if query.is_empty() { return; }
        let Some((_, name)) = crate::pokedex::lookup(&query) else {
            return tell_dialog(Err(format!("No Pok\u{00e9}mon is called \"{query}\".")));
        };
        if sprite::names().contains(&name) {
            if let Some(answer) = with_app(|a| a.join(&name)) {
                tell_dialog(answer);
            }
            return;
        }
        SetWindowTextW(status, wide(&format!("Downloading {name}\u{2026}")).as_ptr());
        EnableWindow(btn, FALSE);
        EnableWindow(edit, FALSE);
        EnableWindow(list, FALSE);
        with_app(|a| a.download(&name, None, true));
    }
}

/// Show how a fetch went. If the dialog was closed meanwhile, say it from the tray.
fn tell_dialog(answer: Result<String, String>) {
    let Some((dlg, host)) = with_app(|a| (a.fetch_dlg, a.host)) else { return };
    let (Ok(text) | Err(text)) = &answer;
    unsafe {
        if dlg.is_null() {
            return balloon(host, text);
        }
        SetWindowTextW(GetDlgItem(dlg, IDC_STATUS as i32), wide(text).as_ptr());
        if answer.is_ok() {
            SetTimer(dlg, TIMER_CLOSE_DLG, 1500, None);
        }
        for id in [IDC_FETCH, IDC_EDIT, IDC_LIST] {
            EnableWindow(GetDlgItem(dlg, id as i32), TRUE);
        }
    }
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

unsafe fn full_screen_app() -> bool {
    let mut state = 0;
    unsafe { SHQueryUserNotificationState(&mut state) };
    matches!(state, QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE)
}

unsafe fn scale(hwnd: HWND) -> usize {
    (unsafe { GetDpiForWindow(hwnd) } as usize * 2 / 96).max(1)
}

fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }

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
        nid.dwInfoFlags = 0x00000001; // NIIF_INFO
        for (i, c) in text.encode_utf16().take(255).enumerate() {
            nid.szInfo[i] = c;
        }
        for (i, c) in "tagalong".encode_utf16().enumerate() {
            nid.szInfoTitle[i] = c;
        }
        Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

fn loword(v: usize) -> u16 { v as u16 }
fn hiword(v: usize) -> u16 { (v >> 16) as u16 }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_bar_shows_progress_to_the_next_level() {
        // Level 6 at 55 / 110 XP: the bar is half full.
        let (w, h) = card_size("Charmander", 96);
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let (bitmap, bits) = canvas(dc, w, h);
            draw_card(dc, 96, "Charmander", false, 305, 0x3070f0);
            GdiFlush();
            let row = std::slice::from_raw_parts(bits.add((w * 42) as usize), w as usize);
            assert_eq!(row.iter().filter(|p| **p & 0xffffff == 0xf07030).count() as i32, (w - 28) / 2);
            DeleteDC(dc);
            DeleteObject(bitmap);
        }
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

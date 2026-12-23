//! Windows: one small layered window + a system-tray icon for configuration.
//! The compositor blends the pet, clicks on its transparent pixels fall through,
//! and it never takes focus. Between ticks the thread is asleep.

use crate::{brain::{Brain, Event}, sprite::{self, Pet}, state};
use std::{cell::RefCell, mem::{size_of, zeroed}, ptr::{null, null_mut}, time::Instant};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{LibraryLoader::GetModuleHandleW, Threading::*},
        UI::{Accessibility::*, HiDpi::*, Shell::*, WindowsAndMessaging::*},
    },
    w,
};

#[link(name = "user32")]
unsafe extern "system" {
    fn SetFocus(hwnd: HWND) -> HWND;
    fn EnableWindow(hwnd: HWND, enable: i32) -> i32;
}

struct App {
    hwnd: HWND,
    name: String,
    pet: Pet,
    brain: Brain,
    dc: HDC,
    bitmap: HBITMAP,
    bits: *mut u32,
    last_tick: Instant,
    shown: Option<((usize, usize), i32, i32)>,
    last_check: Option<Instant>,
    ground: (f32, f32),
    hidden: bool,
    #[allow(dead_code)]
    tray_icon: HICON,
    fetch_dlg: HWND,
    card: HWND,
    /// When the mouse came to rest on the pet.
    hover: Option<Instant>,
    /// What the card says now, to repaint only when that changes.
    carded: Option<(String, u32)>,
}

thread_local!(static APP: RefCell<Option<App>> = const { RefCell::new(None) });

const FALLBACK: &str = "Pikachu";
const MENU_FOLDER: usize = 1;
const MENU_QUIT: usize = 2;
const MENU_FETCH: usize = 3;
const MENU_PETS: usize = 100;

const WM_TRAYICON: u32 = WM_USER + 1;
const TRAY_UID: u32 = 1;

// Fetch-dialog child control IDs.
const IDC_EDIT: u16 = 200;
const IDC_FETCH: u16 = 201;
const IDC_STATUS: u16 = 202;
const IDC_LIST: u16 = 203;
const TIMER_CLOSE_DLG: usize = 99;

pub fn run(name: &str) {
    unsafe {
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
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: inst,
            hCursor: LoadCursorW(null_mut(), IDC_HAND),
            lpszClassName: w!("tagalong"),
            ..zeroed()
        };
        RegisterClassW(&class);

        // Register the fetch-dialog window class once.
        let dlg_class = WNDCLASSW {
            lpfnWndProc: Some(fetch_wndproc),
            hInstance: inst,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: (COLOR_BTNFACE + 1) as _,
            lpszClassName: w!("tagalong_fetch"),
            ..zeroed()
        };
        RegisterClassW(&dlg_class);

        let card_class = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(card_wndproc),
            hInstance: inst,
            lpszClassName: w!("tagalong_card"),
            ..zeroed()
        };
        RegisterClassW(&card_class);

        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.lpszClassName, w!("tagalong"), WS_POPUP,
            0, 0, 1, 1, null_mut(), null_mut(), inst, null(),
        );
        if hwnd.is_null() {
            return alert("Could not create the pet's window.");
        }
        // Clicks pass through the card, and it closes together with the pet that owns it.
        let card = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            card_class.lpszClassName, w!(""), WS_POPUP,
            0, 0, 1, 1, hwnd, null_mut(), inst, null(),
        );
        SetLayeredWindowAttributes(card, 0, 255, LWA_ALPHA);
        // Windows 10 has no rounded corners and ignores this.
        let round = DWMWCP_ROUND;
        DwmSetWindowAttribute(card, DWMWA_WINDOW_CORNER_PREFERENCE as u32, (&raw const round).cast(), size_of_val(&round) as u32);

        let scale = scale(hwnd);
        let (name, pet) = match sprite::load(name, scale) {
            Ok(pet) => (name.to_owned(), pet),
            Err(_) => match crate::fetch::fetch(FALLBACK) {
                Ok(fetched) => match sprite::load(&fetched, scale) {
                    Ok(pet) => (fetched, pet),
                    Err(e) => return alert(&e),
                },
                Err(e) => return alert(&format!("No pets installed.\n\nRun: tagalong fetch pikachu\n\n{e}")),
            },
        };
        let seed = std::time::UNIX_EPOCH.elapsed().map_or(1, |d| d.subsec_nanos());
        let (screen, floor) = ground();
        let icon = pokeball_icon();
        let brain = Brain::new(&name, seed, scale as f32, screen - pet.w as f32, floor, pet.emotes.len());
        let mut app = App {
            hwnd,
            name,
            brain,
            pet,
            dc: CreateCompatibleDC(null_mut()),
            bitmap: null_mut(),
            bits: null_mut(),
            last_tick: Instant::now(),
            shown: None,
            last_check: None,
            ground: (screen, floor),
            hidden: true,
            tray_icon: icon,
            fetch_dlg: null_mut(),
            card,
            hover: None,
            carded: None,
        };
        app.make_canvas();
        APP.set(Some(app));

        add_tray(hwnd, icon);
        watch_taskbar();
        tick();

        let mut msg = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            // Let the fetch dialog handle Tab/Enter when it is open.
            let handled = with_app(|a| {
                !a.fetch_dlg.is_null() && IsDialogMessageW(a.fetch_dlg, &msg) != 0
            }).unwrap_or(false);
            if !handled {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok()?.as_mut().map(f))
}

fn tick() {
    with_app(|a| unsafe { a.tick() });
}

impl App {
    unsafe fn tick(&mut self) {
        unsafe {
            if self.last_check.is_none_or(|t| t.elapsed().as_millis() >= 900) {
                self.last_check = Some(Instant::now());
                self.ground = ground();
                let busy = full_screen_app();
                if busy != self.hidden {
                    self.hidden = busy;
                    ShowWindow(self.hwnd, if busy { SW_HIDE } else { SW_SHOWNOACTIVATE });
                }
            }
            let dt = self.last_tick.elapsed().as_millis() as u32;
            self.last_tick = Instant::now();
            if self.hidden {
                self.hide_card();
                SetTimer(self.hwnd, 1, 1000, None);
                return;
            }
            let (screen, floor) = self.ground;
            let event = self.brain.step(dt, screen - self.pet.w as f32, floor);
            self.handle_event(event);
            self.paint();
            self.update_card();
            let wait = self.brain.wait(&self.pet, floor);
            SetTimer(self.hwnd, 1, if self.hover.is_some() { wait.min(100) } else { wait }, None);
        }
    }

    /// Checked against the pet's whole box, because the mouse "leaves" whenever a frame is see-through under it.
    unsafe fn update_card(&mut self) {
        let Some(since) = self.hover else { return };
        let (x, top) = (self.brain.x as i32, self.brain.y as i32 - self.pet.h as i32);
        let (w, floor) = (self.pet.w as i32, self.ground.1 as i32);
        unsafe {
            let mut at: POINT = zeroed();
            GetCursorPos(&mut at);
            if at.x < x || at.x >= x + w || at.y < top || at.y >= floor {
                return self.hide_card();
            }
            self.brain.stay();
            if since.elapsed().as_millis() < CARD_DELAY {
                return;
            }
            let dpi = GetDpiForWindow(self.hwnd) as i32;
            let (cw, ch) = card_size(&self.name, dpi);
            // Sit just above the head; the box is taller to fit every emote.
            let idle = &self.pet.anims[2].frames[0].0;
            let head = idle.px.iter().position(|p| *p != 0).unwrap_or(0) / idle.w;
            let cx = (x + w / 2 - cw / 2).clamp(0, (self.ground.0 as i32 - cw).max(0));
            let cy = (top + head as i32 - ch - 8 * dpi / 96).max(0);
            SetWindowPos(self.card, null_mut(), cx, cy, cw, ch, SWP_NOACTIVATE | SWP_NOZORDER);
            let now = Some((self.name.clone(), self.brain.xp));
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

    unsafe fn paint(&mut self) {
        let frame = self.brain.frame(&self.pet);
        let pose_key = if self.brain.pose == crate::brain::Pose::Emote { 4 + self.brain.emote_idx() } else { self.brain.pose as usize };
        let (x, y) = (self.brain.x as i32, self.brain.y as i32 - self.pet.h as i32);
        let new = Some(((pose_key, frame), x, y));
        if self.shown == new {
            return;
        }
        let pos = POINT { x, y };
        unsafe {
            if self.shown.is_some_and(|s| s.0 == (pose_key, frame)) {
                UpdateLayeredWindow(self.hwnd, null_mut(), &pos, null(), null_mut(), null(), 0, null(), 0);
            } else {
                let px = self.brain.frame_pixels(&self.pet);
                self.bits.copy_from_nonoverlapping(px.as_ptr(), px.len());
                let size = SIZE { cx: self.pet.w as i32, cy: self.pet.h as i32 };
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8,
                };
                UpdateLayeredWindow(
                    self.hwnd, null_mut(), &pos, &size, self.dc, &POINT { x: 0, y: 0 }, 0, &blend, ULW_ALPHA,
                );
            }
        }
        self.shown = new;
    }

    unsafe fn make_canvas(&mut self) {
        unsafe {
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: self.pet.w as i32,
                biHeight: -(self.pet.h as i32),
                biPlanes: 1,
                biBitCount: 32,
                ..zeroed()
            };
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(self.dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            assert!(!bitmap.is_null(), "out of memory for a tiny bitmap");
            SelectObject(self.dc, bitmap);
            DeleteObject(self.bitmap);
            (self.bitmap, self.bits, self.shown) = (bitmap, bits.cast(), None);
        }
    }

    fn change_pet(&mut self, name: &str) -> Result<(), String> {
        let scale = unsafe { scale(self.hwnd) };
        self.pet = sprite::load(name, scale)?;
        self.brain.set_name(name);
        self.name = name.to_owned();
        self.brain.scale = scale as f32;
        self.brain.set_emotes(self.pet.emotes.len());
        unsafe { self.make_canvas() };
        Ok(())
    }

    fn handle_event(&mut self, event: Event) {
        match event {
            Event::None => {}
            Event::LevelUp(lvl) => {
                self.brain.save();
                balloon(self.hwnd, &format!("{} grew to Lv.{}!", self.name, lvl));
            }
            Event::Evolve { level, into } => {
                self.brain.save();
                // Fetch the evolved form if not installed yet.
                let _ = crate::fetch::fetch(into);
                let old = self.name.clone();
                if sprite::names().iter().any(|n| n == into) {
                    state::carry_xp(self.brain.xp, into);
                }
                if self.change_pet(into).is_ok() {
                    sprite::save(into);
                    balloon(self.hwnd, &format!("{old} evolved into {into}! (Lv.{level})"));
                } else {
                    balloon(self.hwnd, &format!("{old} grew to Lv.{level}!"));
                }
            }
        }
    }
}

// ── Main-window messages ────────────────────────────────────────────

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_TIMER if wp == 1 => tick(),
            WM_LBUTTONDOWN => { with_app(|a| { let e = a.brain.poke(); a.handle_event(e); }); tick(); }
            WM_RBUTTONUP => tray_menu(hwnd),
            WM_MOUSEMOVE => {
                let new = with_app(|a| {
                    let new = a.hover.is_none();
                    a.hover.get_or_insert_with(Instant::now);
                    new
                });
                if new == Some(true) { tick(); }
            }
            // Shutting down or signing out never sends WM_DESTROY.
            WM_ENDSESSION if wp != 0 => { with_app(|a| a.brain.save()); }
            WM_DPICHANGED | WM_DISPLAYCHANGE => {
                with_app(|a| { a.ground = ground(); a.change_pet(&a.name.clone()) });
                tick();
            }
            WM_TRAYICON => {
                let event = (lp & 0xFFFF) as u32;
                match event {
                    WM_RBUTTONUP | WM_CONTEXTMENU => tray_menu(hwnd),
                    WM_LBUTTONDBLCLK => { with_app(|a| { let e = a.brain.poke(); a.handle_event(e); }); tick(); }
                    _ => {}
                }
            }
            WM_DESTROY => {
                with_app(|a| a.brain.save());
                remove_tray(hwnd);
                PostQuitMessage(0);
            }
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

unsafe fn tray_menu(hwnd: HWND) {
    let names = sprite::names();
    let current = with_app(|a| { a.hide_card(); a.name.clone() }).unwrap_or_default();
    unsafe {
        let root = CreatePopupMenu();
        let split = names.len() > 8;
        let mut group = (String::new(), null_mut());
        for (i, name) in names.iter().enumerate() {
            let letter: String = name.chars().take(1).flat_map(char::to_uppercase).collect();
            if split && group.0 != letter {
                group = (letter, CreatePopupMenu());
                AppendMenuW(root, MF_POPUP, group.1 as usize, wide(&group.0).as_ptr());
            }
            let check = if *name == current { MF_CHECKED } else { 0 };
            let lvl = state::level(state::load_xp(name));
            let label = wide(&format!("{} Lv.{lvl}", name.replace('&', "&&")));
            AppendMenuW(if split { group.1 } else { root }, MF_STRING | check, MENU_PETS + i, label.as_ptr());
        }
        AppendMenuW(root, MF_SEPARATOR, 0, null());
        AppendMenuW(root, MF_STRING, MENU_FETCH, w!("Fetch Pok\u{00E9}mon\u{2026}"));
        AppendMenuW(root, MF_STRING, MENU_FOLDER, w!("Open pets folder"));
        AppendMenuW(root, MF_SEPARATOR, 0, null());
        AppendMenuW(root, MF_STRING, MENU_QUIT, w!("Quit"));

        let mut at = zeroed();
        GetCursorPos(&mut at);
        SetForegroundWindow(hwnd);
        let picked = TrackPopupMenu(root, TPM_RETURNCMD | TPM_BOTTOMALIGN, at.x, at.y, 0, hwnd, null()) as usize;
        DestroyMenu(root);

        match picked {
            0 => {}
            MENU_FETCH => show_fetch_dialog(hwnd),
            MENU_FOLDER => {
                let dir = sprite::packs_dir();
                let _ = std::fs::create_dir_all(&dir);
                ShellExecuteW(hwnd, w!("open"), wide(&dir.to_string_lossy()).as_ptr(), null(), null(), SW_SHOWNORMAL);
            }
            MENU_QUIT => { DestroyWindow(hwnd); }
            n => {
                let name = &names[n - MENU_PETS];
                match with_app(|a| a.change_pet(name)) {
                    Some(Err(e)) => alert(&e),
                    _ => sprite::save(name),
                }
                tick();
            }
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
        with_app(|a| draw_card(dc, GetDpiForWindow(hwnd) as i32, &a.name, a.brain.xp, accent(&a.pet)));
        EndPaint(hwnd, &ps);
        0
    }
}

unsafe fn draw_card(dc: HDC, dpi: i32, name: &str, xp: u32, accent: u32) {
    let s = |n: i32| n * dpi / 96;
    let (w, h) = card_size(name, dpi);
    let (pad, right) = (s(14), w - s(14));
    let (got, need) = state::progress(xp);
    let fill = |l, t, r, b, color| unsafe {
        let brush = CreateSolidBrush(color);
        FillRect(dc, &RECT { left: l, top: t, right: r, bottom: b }, brush);
        DeleteObject(brush);
    };
    let write = |text: &str, top: i32, size: i32, weight: u32, color, align| unsafe {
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
    write(name, 9, 16, FW_SEMIBOLD, TEXT, DT_LEFT);
    write(&format!("Lv. {}", state::level(xp)), 9, 16, FW_SEMIBOLD, accent, DT_RIGHT);
    fill(pad, s(39), right, s(45), 0x4a423c);
    fill(pad, s(39), pad + (right - pad) * got as i32 / need as i32, s(45), accent);
    write(&format!("{got} / {need} XP"), 49, 12, FW_NORMAL, DIM, DT_LEFT);
    if let Some((into, at)) = state::evolution(name) {
        let when = if state::level(xp) >= at { "at the next level".to_owned() } else { format!("at Lv. {at}") };
        write(&format!("Evolves into {into} {when}"), 68, 12, FW_NORMAL, TEXT, DT_LEFT);
    }
}

/// The pet's most common vivid colour as a COLORREF, bright enough to read on the dark card.
fn accent(pet: &Pet) -> u32 {
    let mut seen = std::collections::HashMap::<[u32; 3], u32>::new();
    for p in &pet.anims[2].frames[0].0.px {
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

        SetWindowTextW(status, wide(&format!("Downloading {query}\u{2026}")).as_ptr());
        EnableWindow(btn, FALSE);
        EnableWindow(edit, FALSE);
        let mut m: MSG = zeroed();
        while PeekMessageW(&mut m, hwnd, WM_PAINT, WM_PAINT, PM_REMOVE) != 0 {
            DispatchMessageW(&m);
        }

        match crate::fetch::fetch(&query) {
            Ok(name) => {
                with_app(|a| { let _ = a.change_pet(&name); });
                sprite::save(&name);
                tick();
                SetWindowTextW(status, wide(&format!("Switched to {name}!")).as_ptr());
                SetTimer(hwnd, TIMER_CLOSE_DLG, 1500, None);
            }
            Err(e) => {
                SetWindowTextW(status, wide(&e).as_ptr());
                EnableWindow(btn, TRUE);
                EnableWindow(edit, TRUE);
            }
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
        with_app(|a| a.ground = ground());
        tick();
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
        let (name, xp, color) = ("Charmander", 305, 0x3070f0);
        let (w, h) = card_size(name, 96);
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..zeroed()
            };
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            SelectObject(dc, bitmap);
            draw_card(dc, 96, name, xp, color);
            GdiFlush();
            let row = std::slice::from_raw_parts(bits.cast::<u32>().add((w * 42) as usize), w as usize);
            let filled = row.iter().filter(|p| **p & 0xffffff == 0xf07030).count() as i32;
            assert_eq!(filled, (w - 28) / 2);
            DeleteDC(dc);
            DeleteObject(bitmap);
        }
    }
}

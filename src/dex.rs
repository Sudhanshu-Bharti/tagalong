//! Windows: the Pokédex window. Shows what has been collected, and which wild one to look for.
//! It draws only when something changes, and frees everything when closed.

use crate::{
    platform::{ACCENT, BACK, DIM, PANEL, TEXT, canvas, fill, new_font, pokeball_icon, with_app, write},
    pokedex,
    sprite::{self, Frame, SILHOUETTES_ACROSS, THUMB},
    state, wild,
};
use std::{cell::RefCell, collections::{HashMap, HashSet}, mem::{size_of, size_of_val, zeroed}, ptr::{null, null_mut}};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::LibraryLoader::GetModuleHandleW,
        UI::{Controls::*, HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    w,
};

struct Dex {
    hwnd: HWND,
    grid: HWND,
    edit: HWND,
    only: HWND,
    font: HFONT,
    /// Number and name. Pets the user made themselves come first, as number 0.
    all: Vec<(u32, String)>,
    /// Which of `all` match the search.
    list: Vec<usize>,
    own: HashMap<String, Own>,
    /// Loaded the first time each one scrolls into view.
    pictures: HashMap<String, Option<Frame>>,
    shapes: Frame,
    has_shape: Vec<bool>,
    collected_only: bool,
    selected: usize,
    scroll: i32,
    note: String,
    tracked: Option<String>,
    /// Where the mouse was last seen in the grid, as Windows packs it.
    mouse: LPARAM,
}

struct Own {
    xp: u32,
    shiny: bool,
    /// Has been in its Mega form.
    mega: bool,
}

thread_local!(static DEX: RefCell<Option<Dex>> = const { RefCell::new(None) });

const ID_EDIT: i32 = 200;
const ID_ONLY: i32 = 201;
const HEADER: i32 = 56;
const FOOTER: i32 = 74;
const HINT: &str = "Click one of yours to bring it out, or another to track it.";
const CREDIT: &str = "Sprites: PMDCollab/SpriteCollab, CC BY-NC 4.0";

/// Do not call window functions that send messages inside `f`: their handlers need the Dex too.
fn with_dex<R>(f: impl FnOnce(&mut Dex) -> R) -> Option<R> {
    DEX.with(|d| d.try_borrow_mut().ok()?.as_mut().map(f))
}

/// Null when closed.
pub fn window() -> HWND {
    with_dex(|d| d.hwnd).unwrap_or(null_mut())
}

pub fn show(host: HWND) {
    unsafe {
        if !window().is_null() {
            ShowWindow(window(), SW_RESTORE);
            SetForegroundWindow(window());
            return;
        }
        let inst = GetModuleHandleW(null());
        static REGISTER: std::sync::Once = std::sync::Once::new();
        REGISTER.call_once(|| {
            for (name, proc, icon) in [
                (w!("tagalong_dex"), wndproc as unsafe extern "system" fn(_, _, _, _) -> _, pokeball_icon()),
                (w!("tagalong_grid"), grid_wndproc, null_mut()),
            ] {
                RegisterClassW(&WNDCLASSW {
                    style: CS_HREDRAW | CS_VREDRAW,
                    lpfnWndProc: Some(proc),
                    hInstance: inst,
                    hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                    hIcon: icon,
                    lpszClassName: name,
                    ..zeroed()
                });
            }
        });
        let dpi = GetDpiForWindow(host) as i32;
        let (tw, th) = tile(dpi);
        let mut r = RECT { left: 0, top: 0, right: tw * 6 + GetSystemMetricsForDpi(SM_CXVSCROLL, dpi as u32), bottom: th * 9 / 2 + (HEADER + FOOTER) * dpi / 96 };
        AdjustWindowRectExForDpi(&mut r, WS_OVERLAPPEDWINDOW, 0, WS_EX_APPWINDOW, dpi as u32);
        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW, w!("tagalong_dex"), w!("Pok\u{e9}dex"), WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT, CW_USEDEFAULT, r.right - r.left, r.bottom - r.top, host, null_mut(), inst, null(),
        );
        if hwnd.is_null() {
            return;
        }
        let dark: i32 = 1;
        DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, (&raw const dark).cast(), size_of_val(&dark) as u32);
        let child = |class, text, style, id: i32| CreateWindowExW(
            0, class, text, WS_CHILD | WS_VISIBLE | WS_TABSTOP | style, 0, 0, 0, 0, hwnd, id as _, inst, null(),
        );
        let edit = child(w!("EDIT"), w!(""), ES_AUTOHSCROLL as u32, ID_EDIT);
        let only = child(w!("BUTTON"), w!("Collected only"), BS_OWNERDRAW as u32, ID_ONLY);
        let grid = child(w!("tagalong_grid"), w!("Pok\u{e9}mon"), WS_VSCROLL, 0);
        SetWindowTheme(grid, w!("DarkMode_Explorer"), null());

        let shapes = sprite::silhouettes();
        let mut all: Vec<(u32, String)> = sprite::names().into_iter()
            .filter(|n| pokedex::lookup(n).is_none_or(|p| p.1 != *n))
            .map(|n| (0, n))
            .collect();
        all.extend(pokedex::search(""));
        let has_shape = all.iter().map(|(id, _)| *id > 0 && shape(&shapes, *id).any(|solid| solid)).collect();
        with_app(|a| a.save_xp());
        DEX.set(Some(Dex {
            hwnd, grid, edit, only,
            font: null_mut(),
            list: Vec::new(),
            own: HashMap::new(),
            pictures: HashMap::new(),
            all, shapes, has_shape,
            collected_only: false,
            selected: 0,
            scroll: 0,
            note: HINT.to_owned(),
            tracked: None,
            mouse: -1,
        }));
        use_font(dpi);
        refresh();
        layout();
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        SetFocus(edit);
    }
}

/// Say something in the window. False if it is closed.
pub fn tell(text: &str) -> bool {
    let open = with_dex(|d| d.note = text.to_owned()).is_some();
    refresh();
    open
}

/// The collection or the party changed.
pub fn refresh() {
    with_dex(|d| {
        d.own = sprite::names().into_iter()
            .map(|n| (n.clone(), Own { xp: state::load_xp(&n), shiny: state::is_shiny(&n), mega: sprite::mega_dir(&n).join("AnimData.xml").is_file() }))
            .collect();
        d.pictures.clear();
        d.tracked = sprite::tracked();
    });
    search();
}

/// Apply the search box and the filter.
fn search() {
    let Some(edit) = with_dex(|d| d.edit) else { return };
    let mut buf = [0u16; 64];
    let len = unsafe { GetWindowTextW(edit, buf.as_mut_ptr(), buf.len() as i32) };
    let query = String::from_utf16_lossy(&buf[..len as usize]).trim().to_lowercase();
    with_dex(|d| {
        d.list = (0..d.all.len())
            .filter(|i| {
                let (id, name) = &d.all[*i];
                (name.to_lowercase().contains(&query) || id.to_string() == query)
                    && (!d.collected_only || d.own.contains_key(name))
            })
            .collect();
        d.selected = d.selected.min(d.list.len().saturating_sub(1));
    });
    scroll_to(|d| d.scroll);
}

fn tile(dpi: i32) -> (i32, i32) {
    let art = THUMB as i32 * zoom(dpi);
    (art + 20 * dpi / 96, art + 54 * dpi / 96)
}

/// Screen pixels per art pixel, the same as for the pets.
fn zoom(dpi: i32) -> i32 {
    (dpi * 2 / 96).max(1)
}

fn columns(width: i32, dpi: i32) -> i32 {
    (width / tile(dpi).0).max(1)
}

fn client(hwnd: HWND) -> (i32, i32, i32) {
    unsafe {
        let mut r = zeroed();
        GetClientRect(hwnd, &mut r);
        (r.right, r.bottom, GetDpiForWindow(hwnd) as i32)
    }
}

/// Scroll to where `f` says, as far as there is something to see, and redraw.
fn scroll_to(f: impl FnOnce(&Dex) -> i32) {
    let Some((hwnd, grid)) = with_dex(|d| (d.hwnd, d.grid)) else { return };
    let (w, h, dpi) = client(grid);
    let Some((pos, all)) = with_dex(|d| {
        let all = (d.list.len() as i32 + columns(w, dpi) - 1) / columns(w, dpi) * tile(dpi).1;
        d.scroll = f(d).clamp(0, (all - h).max(0));
        (d.scroll, all)
    }) else { return };
    unsafe {
        let info = SCROLLINFO {
            cbSize: size_of::<SCROLLINFO>() as u32, fMask: SIF_ALL | SIF_DISABLENOSCROLL,
            nMin: 0, nMax: all - 1, nPage: h as u32, nPos: pos, nTrackPos: 0,
        };
        SetScrollInfo(grid, SB_VERT, &info, TRUE);
        InvalidateRect(grid, null(), FALSE);
        InvalidateRect(hwnd, null(), FALSE);
    }
}

fn scroll_by(px: i32) {
    scroll_to(|d| d.scroll + px);
}

fn select(i: usize) {
    if let Some((hwnd, grid)) = with_dex(|d| { let new = d.selected != i; d.selected = i; new.then_some((d.hwnd, d.grid)) }).flatten() {
        unsafe {
            InvalidateRect(grid, null(), FALSE);
            // The footer describes it.
            InvalidateRect(hwnd, null(), FALSE);
        }
    }
}

unsafe fn use_font(dpi: i32) {
    unsafe {
        let font = new_font(15 * dpi / 96, FW_NORMAL);
        let Some((edit, old)) = with_dex(|d| (d.edit, std::mem::replace(&mut d.font, font))) else { return };
        SendMessageW(edit, WM_SETFONT, font as _, 1);
        DeleteObject(old);
    }
}

unsafe fn layout() {
    let Some((hwnd, grid, edit, only)) = with_dex(|d| (d.hwnd, d.grid, d.edit, d.only)) else { return };
    let (w, h, dpi) = client(hwnd);
    let s = |n: i32| n * dpi / 96;
    unsafe {
        MoveWindow(edit, s(76), s(18), s(166), s(22), TRUE);
        MoveWindow(only, s(262), s(12), s(116), s(32), TRUE);
        MoveWindow(grid, 0, s(HEADER), w, (h - s(HEADER + FOOTER)).max(0), TRUE);
    }
    scroll_by(0);
}

/// Bring it out, send it home, or start or stop tracking it.
fn activate(i: usize) {
    let Some(Some((name, owned, has_shape))) = with_dex(|d| {
        let at = *d.list.get(i)?;
        let name = d.all[at].1.clone();
        Some((name.clone(), d.own.contains_key(&name), d.has_shape[at]))
    }) else { return };
    let text = if owned {
        let Some(Ok(text) | Err(text)) = with_app(|a| a.toggle(&name)) else { return };
        text
    } else if with_dex(|d| d.tracked.as_ref() == Some(&name)) == Some(true) {
        sprite::track(None);
        format!("You stopped tracking {name}.")
    } else if has_shape {
        sprite::track(Some(&name));
        let level = state::evolves_at(&name);
        let night = if wild::only_at_night(&name) { " It only comes out at night." } else { "" };
        let strong = if level > 0 { format!(" It will be Lv. {level} or higher.") } else { String::new() };
        format!("Tracking {name}: it is far more likely to turn up.{night}{strong}")
    } else {
        format!("SpriteCollab has no sprite for {name} yet.")
    };
    tell(&text);
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_COMMAND => match ((wp & 0xffff) as i32, (wp >> 16) as u32) {
                (ID_EDIT, EN_CHANGE) => {
                    with_dex(|d| (d.selected, d.scroll) = (0, 0));
                    search();
                }
                (ID_ONLY, BN_CLICKED) => {
                    with_dex(|d| { d.collected_only = !d.collected_only; (d.selected, d.scroll) = (0, 0); });
                    InvalidateRect(lp as HWND, null(), FALSE);
                    search();
                }
                (IDOK, _) => if let Some(i) = with_dex(|d| d.selected) { activate(i) },
                (IDCANCEL, _) => { DestroyWindow(hwnd); }
                _ => {}
            },
            WM_SIZE => layout(),
            WM_GETMINMAXINFO => {
                let dpi = GetDpiForWindow(hwnd) as i32;
                (*(lp as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: 560 * dpi / 96, y: 320 * dpi / 96 };
            }
            WM_DPICHANGED => {
                let r = &*(lp as *const RECT);
                use_font((wp & 0xffff) as i32);
                SetWindowPos(hwnd, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                layout();
            }
            WM_MOUSEWHEEL => scroll_by(-((wp >> 16) as i16 as i32) * tile(GetDpiForWindow(hwnd) as i32).1 / 120),
            WM_CTLCOLOREDIT => {
                let dc = wp as HDC;
                SetTextColor(dc, TEXT);
                SetBkColor(dc, PANEL);
                SetDCBrushColor(dc, PANEL);
                return GetStockObject(DC_BRUSH) as LRESULT;
            }
            WM_DRAWITEM => {
                let item = &*(lp as *const DRAWITEMSTRUCT);
                let on = with_dex(|d| d.collected_only).unwrap_or(false);
                let mut r = item.rcItem;
                fill(item.hDC, r, if item.itemState & ODS_FOCUS != 0 { TEXT } else { PANEL });
                InflateRect(&mut r, -2, -2);
                fill(item.hDC, r, if on { ACCENT } else { PANEL });
                let size = 13 * GetDpiForWindow(hwnd) as i32 / 96;
                write(item.hDC, "Collected only", r, size, FW_NORMAL, if on { BACK } else { TEXT }, DT_CENTER);
                return 1;
            }
            WM_PAINT => {
                let mut ps = zeroed();
                let dc = BeginPaint(hwnd, &mut ps);
                let (w, h, dpi) = client(hwnd);
                with_dex(|d| draw_frame(dc, d, w, h, dpi));
                EndPaint(hwnd, &ps);
            }
            WM_ERASEBKGND => return 1,
            WM_DESTROY => {
                if let Some(d) = DEX.take() {
                    DeleteObject(d.font);
                }
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        0
    }
}

unsafe extern "system" fn grid_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let (w, h, dpi) = client(hwnd);
        let (tw, th) = tile(dpi);
        let hit = || {
            let (x, y) = (lp as i16 as i32, (lp >> 16) as i16 as i32);
            let i = with_dex(|d| (y + d.scroll) / th * columns(w, dpi) + x / tw)?;
            (x >= 0 && x / tw < columns(w, dpi) && with_dex(|d| (i as usize) < d.list.len())?).then_some(i as usize)
        };
        match msg {
            WM_PAINT => {
                let mut ps = zeroed();
                let dc = BeginPaint(hwnd, &mut ps);
                if w > 0 && h > 0 {
                    let (out, busy) = with_app(|a| (a.names_out(), a.downloads.iter().cloned().collect())).unwrap_or_default();
                    let mem = CreateCompatibleDC(dc);
                    let (bitmap, bits) = canvas(mem, w, h);
                    let px = std::slice::from_raw_parts_mut(bits, (w * h) as usize);
                    with_dex(|d| draw_grid(mem, px, d, &out, &busy, GetFocus() == hwnd, w, h, dpi));
                    BitBlt(dc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
                    DeleteDC(mem);
                    DeleteObject(bitmap);
                }
                EndPaint(hwnd, &ps);
            }
            WM_ERASEBKGND => return 1,
            // Windows also sends this when the mouse is still, which would undo a choice made by keyboard.
            WM_MOUSEMOVE => if with_dex(|d| std::mem::replace(&mut d.mouse, lp) != lp) == Some(true) && let Some(i) = hit() { select(i) },
            WM_LBUTTONDOWN => { SetFocus(hwnd); }
            WM_LBUTTONUP => if let Some(i) = hit() { activate(i) },
            WM_SETFOCUS | WM_KILLFOCUS => { InvalidateRect(hwnd, null(), FALSE); }
            WM_GETDLGCODE => return DLGC_WANTARROWS as LRESULT,
            WM_KEYDOWN => {
                let Some((at, count)) = with_dex(|d| (d.selected as i32, d.list.len() as i32)) else { return 0 };
                let cols = columns(w, dpi);
                let to = match wp as u16 {
                    VK_LEFT => at - 1,
                    VK_RIGHT => at + 1,
                    VK_UP => at - cols,
                    VK_DOWN => at + cols,
                    VK_PRIOR => at - (h / th).max(1) * cols,
                    VK_NEXT => at + (h / th).max(1) * cols,
                    VK_HOME => 0,
                    VK_END => count - 1,
                    VK_SPACE => { activate(at as usize); return 0; }
                    _ => return 0,
                };
                select(to.clamp(0, (count - 1).max(0)) as usize);
                // Bring the row into view.
                scroll_to(|d| {
                    let top = d.selected as i32 / cols * th;
                    d.scroll.min(top).max(top + th - h)
                });
            }
            WM_VSCROLL => match (wp & 0xffff) as i32 {
                SB_LINEUP => scroll_by(-th / 2),
                SB_LINEDOWN => scroll_by(th / 2),
                SB_PAGEUP => scroll_by(-h),
                SB_PAGEDOWN => scroll_by(h),
                SB_THUMBTRACK => {
                    let mut info = SCROLLINFO { cbSize: size_of::<SCROLLINFO>() as u32, fMask: SIF_TRACKPOS, ..zeroed() };
                    GetScrollInfo(hwnd, SB_VERT, &mut info);
                    scroll_to(|_| info.nTrackPos);
                }
                _ => {}
            },
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        0
    }
}

/// Everything around the grid.
unsafe fn draw_frame(dc: HDC, d: &Dex, w: i32, h: i32, dpi: i32) {
    let s = |n: i32| n * dpi / 96;
    let rect = |left, top, right, bottom| RECT { left, top, right, bottom };
    unsafe {
        fill(dc, rect(0, 0, w, s(HEADER)), BACK);
        fill(dc, rect(0, h - s(FOOTER), w, h), BACK);
        fill(dc, rect(s(14), s(12), s(250), s(44)), PANEL);
        write(dc, "Search", rect(s(24), s(12), s(76), s(44)), s(13), FW_NORMAL, DIM, DT_LEFT);
        let real = |name: &String| d.own.contains_key(name);
        let got = d.all.iter().filter(|(id, name)| *id > 0 && real(name)).count();
        let all = d.all.iter().zip(&d.has_shape).filter(|((id, name), shape)| **shape || *id > 0 && real(name)).count();
        write(dc, &format!("{got} / {all} collected"), rect(s(386), s(12), w - s(14), s(44)), s(15), FW_SEMIBOLD, ACCENT, DT_RIGHT);
        let foot = |left, right, top, bottom| rect(left, h - s(top), right, h - s(bottom));
        let split = w - s(270);
        if let Some((id, name)) = d.list.get(d.selected).map(|at| &d.all[*at]) {
            for (i, text) in about(*id, name).iter().enumerate() {
                let top = 72 - 20 * i as i32;
                write(dc, text, foot(s(14), w - s(14), top, top - 20), s(12), FW_NORMAL, DIM, DT_LEFT);
            }
        }
        write(dc, &d.note, foot(s(14), if d.note == HINT { split } else { w - s(14) }, 28, 4), s(12), FW_NORMAL, TEXT, DT_LEFT);
        if d.note == HINT {
            write(dc, CREDIT, foot(split + s(8), w - s(14), 28, 4), s(11), FW_NORMAL, DIM, DT_RIGHT);
        }
    }
}

/// Two lines about a Pokémon.
fn about(id: u32, name: &str) -> [String; 2] {
    let Some(s) = wild::species(name) else { return [name.to_owned(), String::new()] };
    let [hp, attack, defense, sp_attack, sp_defense, speed] = s.stats;
    [
        format!("#{id:04} {name}   {}   Weak to {}", s.types, s.weaknesses().join(", ")),
        format!("HP {hp}   Attack {attack}   Defense {defense}   Sp. Atk {sp_attack}   Sp. Def {sp_defense}   Speed {speed}"),
    ]
}

/// `px` are the pixels behind `dc`.
unsafe fn draw_grid(dc: HDC, px: &mut [u32], d: &mut Dex, out: &[String], busy: &HashSet<String>, focused: bool, w: i32, h: i32, dpi: i32) {
    let s = |n: i32| n * dpi / 96;
    let (tw, th) = tile(dpi);
    let cols = columns(w, dpi);
    let first = d.scroll / th * cols;
    let seen: Vec<(usize, usize, RECT)> = (first..(first + (h / th + 2) * cols).min(d.list.len() as i32))
        .map(|i| {
            let (left, top) = (i % cols * tw, i / cols * th - d.scroll);
            (i as usize, d.list[i as usize], RECT { left, top, right: left + tw, bottom: top + th })
        })
        .collect();
    unsafe {
        fill(dc, RECT { left: 0, top: 0, right: w, bottom: h }, BACK);
        for (i, at, r) in &seen {
            if *i == d.selected {
                if focused {
                    fill(dc, *r, TEXT);
                }
                fill(dc, RECT { left: r.left + 2, top: r.top + 2, right: r.right - 2, bottom: r.bottom - 2 }, PANEL);
            }
            if out.contains(&d.all[*at].1) {
                fill(dc, RECT { left: r.left + s(10), top: r.bottom - s(6), right: r.right - s(10), bottom: r.bottom - s(3) }, ACCENT);
            }
        }
        GdiFlush();
    }
    for (_, at, r) in &seen {
        let (id, name) = &d.all[*at];
        let corner = (r.left + s(10), r.top + s(14));
        if d.own.contains_key(name) {
            let picture = d.pictures.entry(name.clone())
                .or_insert_with(|| sprite::thumb(&sprite::packs_dir().join(name)).ok());
            if let Some(f) = picture {
                stamp(px, w, h, corner, zoom(dpi), f.px.iter().copied());
            }
        } else if d.has_shape[*at] {
            stamp(px, w, h, corner, zoom(dpi), shape(&d.shapes, *id).map(|solid| if solid { 0xff5c_646e } else { 0 }));
        }
    }
    for (_, at, r) in &seen {
        let (id, name) = &d.all[*at];
        let own = d.own.get(name);
        let line = |top, bottom| RECT { left: r.left + s(4), top: r.bottom - s(top), right: r.right - s(4), bottom: r.bottom - s(bottom) };
        let below = match own {
            Some(o) => format!("{}Lv. {}", if o.shiny { "\u{2605} " } else { "" }, state::level(o.xp)),
            None if busy.contains(name) => "Fetching\u{2026}".to_owned(),
            None if d.tracked.as_ref() == Some(name) => "Tracking".to_owned(),
            None if d.has_shape[*at] => format!("#{id:04}"),
            None => "No sprite yet".to_owned(),
        };
        unsafe {
            if let Some(mega) = state::mega(name) {
                let corner = RECT { left: r.left, top: r.top + s(1), right: r.right - s(6), bottom: r.top + s(14) };
                let color = if own.is_some_and(|o| o.mega) { ACCENT } else { DIM };
                write(dc, if mega.is_primal() { "Primal" } else { "Mega" }, corner, s(10), FW_SEMIBOLD, color, DT_RIGHT);
            }
            write(dc, name, line(39, 23), s(12), if own.is_some() { FW_SEMIBOLD } else { FW_NORMAL }, if own.is_some() { TEXT } else { DIM }, DT_CENTER);
            write(dc, &below, line(23, 8), s(11), FW_NORMAL, if own.is_some_and(|o| o.shiny) || d.tracked.as_ref() == Some(name) { ACCENT } else { DIM }, DT_CENTER);
        }
    }
}

/// The pixels of one tile in the silhouette sheet.
fn shape(shapes: &Frame, id: u32) -> impl Iterator<Item = bool> + '_ {
    let at = id as usize - 1;
    let (left, top) = (at % SILHOUETTES_ACROSS * THUMB, at / SILHOUETTES_ACROSS * THUMB);
    (0..THUMB * THUMB).map(move |i| shapes.px[(top + i / THUMB) * shapes.w + left + i % THUMB] & 1 != 0)
}

/// Draw a tile picture enlarged, over what is already there. Parts outside are skipped.
fn stamp(px: &mut [u32], w: i32, h: i32, (left, top): (i32, i32), zoom: i32, art: impl Iterator<Item = u32>) {
    for (i, p) in art.enumerate().filter(|(_, p)| *p != 0) {
        let (ax, ay) = ((i % THUMB) as i32, (i / THUMB) as i32);
        for y in (top + ay * zoom).max(0)..(top + (ay + 1) * zoom).min(h) {
            for x in (left + ax * zoom).max(0)..(left + (ax + 1) * zoom).min(w) {
                let under = &mut px[(y * w + x) as usize];
                let rest = 255 - (p >> 24);
                let mix = |shift: u32| ((p >> shift & 255) + (*under >> shift & 255) * rest / 255) << shift;
                *under = mix(16) | mix(8) | mix(0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamping_enlarges_and_stays_inside() {
        let mut px = vec![0x10_1010; 4 * 3];
        let mut art = vec![0u32; THUMB * THUMB];
        (art[0], art[1]) = (0xffff_0000, 0x8000_0080);
        // Half of the first pixel is off the left edge.
        stamp(&mut px, 4, 3, (-1, 0), 2, art.into_iter());
        assert_eq!(px[..4], [0xff_0000, 0x07_0787, 0x07_0787, 0x10_1010]);
        assert_eq!(px[4..8], px[..4].to_vec()[..]);
        assert_eq!(px[8..], [0x10_1010; 4]);
    }

    #[test]
    fn pikachu_has_a_silhouette_and_newer_ones_may_not() {
        let shapes = sprite::silhouettes();
        assert!(shape(&shapes, 25).any(|s| s) && !shape(&shapes, 25).all(|s| s));
        assert_eq!(shape(&shapes, 1025).count(), THUMB * THUMB);
    }
}

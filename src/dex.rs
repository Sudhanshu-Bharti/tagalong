//! Windows: the Pokédex window. Shows what has been collected, and which wild one to look for.
//! It draws only what changes, and frees everything when closed.

use crate::{
    platform::{ACCENT, BACK, DIM, PANEL, TEXT, canvas, event, fill, new_font, pokeball_icon, wide, with_app, write},
    items, pokedex,
    sprite::{self, Anim, CLASSIC, Frame, PICTURES_ACROSS, THUMB},
    state,
    wild::{self, Species},
};
use std::{cell::RefCell, cmp::Reverse, collections::HashMap, mem::{size_of, size_of_val, zeroed}, ptr::{null, null_mut}, time::{Instant, SystemTime}};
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
    /// One for each of `FILTERS`.
    buttons: [HWND; 4],
    /// Brings the shown one out, sends it home or tracks it.
    action: HWND,
    bag: HWND,
    font: HFONT,
    /// Number and name. Pets the user made themselves come first, as number 0.
    all: Vec<(u32, String)>,
    species: Vec<Species>,
    /// Which of `all` match the search and the filters.
    list: Vec<usize>,
    /// The choice in each of the filter menus.
    filter: [usize; 4],
    own: HashMap<String, Own>,
    /// The pets on the taskbar.
    out: Vec<String>,
    /// Loaded the first time each one is drawn, by folder.
    pictures: HashMap<String, Option<Frame>>,
    shapes: Frame,
    has_shape: Vec<bool>,
    /// The one in the panel on the right, as a place in `all`.
    shown: usize,
    /// Everything it can do, one after the other. Only for collected ones.
    show_reel: Option<Anim>,
    started: Instant,
    /// Pictures around the grid that lead to a Pokémon when clicked.
    links: Vec<(RECT, usize)>,
    scroll: i32,
    note: String,
    tracked: Option<String>,
}

struct Own {
    xp: u32,
    shiny: bool,
    /// Has been in its Mega form.
    mega: bool,
    since: SystemTime,
}

thread_local!(static DEX: RefCell<Option<Dex>> = const { RefCell::new(None) });

const ID_EDIT: i32 = 200;
const ID_ACTION: i32 = 201;
/// The first of the four filter buttons.
const ID_FILTER: i32 = 210;
const ID_BAG: i32 = 214;
/// Read the collection and the party again.
const WM_RELOAD: u32 = WM_APP;

const HEADER: i32 = 56;
const PARTY_ROW: i32 = 58;
const FOOTER: i32 = 30;
const SIDE: i32 = 268;
const HINT: &str = "Double-click a Pok\u{e9}mon to bring it out or track it.";
const CREATIVE_HINT: &str = "Double-click any Pok\u{e9}mon to bring it out.";
const CREDIT: &str = "Sprites: PMDCollab/SpriteCollab, CC BY-NC 4.0";

// Places in `Dex::filter`. The first choice of each filter leaves everything in.
const SHOW: usize = 0;
const TYPE: usize = 1;
const REGION: usize = 2;
const SORT: usize = 3;

/// Each with its last Pokédex number.
const REGIONS: [(&str, u32); 9] = [
    ("Kanto", 151), ("Johto", 251), ("Hoenn", 386), ("Sinnoh", 493), ("Unova", 649),
    ("Kalos", 721), ("Alola", 809), ("Galar", 905), ("Paldea", 1025),
];

/// The choices in one of the filter menus.
fn choices(filter: usize) -> Vec<&'static str> {
    match filter {
        SHOW if sprite::creative() => vec!["All Pok\u{e9}mon", "Downloaded", "Not downloaded", "Shiny", "Can go Mega"],
        SORT if sprite::creative() => vec!["By number", "By newest"],
        SHOW => vec!["All Pok\u{e9}mon", "Collected", "Not collected", "Shiny", "Can go Mega"],
        TYPE => ["Any type"].into_iter().chain(wild::types()).collect(),
        REGION => ["All regions"].into_iter().chain(REGIONS.iter().map(|r| r.0)).collect(),
        _ => vec!["By number", "By newest", "By level"],
    }
}

fn in_region(choice: usize, id: u32) -> bool {
    choice == 0 || id > 0 && REGIONS.iter().position(|r| id <= r.1) == Some(choice - 1)
}

/// Whether one Pokémon passes the filters. The search box comes on top of this.
fn passes(filter: &[usize; 4], id: u32, name: &str, species: Option<&Species>, own: Option<&Own>) -> bool {
    let show = match filter[SHOW] {
        1 => own.is_some(),
        2 => own.is_none(),
        3 => own.is_some_and(|o| o.shiny),
        4 => state::mega(name).is_some(),
        _ => true,
    };
    let kind = filter[TYPE] == 0
        || species.is_some_and(|s| s.types.split('/').any(|t| wild::types().nth(filter[TYPE] - 1) == Some(t)));
    show && kind && in_region(filter[REGION], id)
}

impl Dex {
    /// The Pokédex number, or 0 for someone's own creation.
    fn number(&self, at: usize) -> u32 {
        if self.all[at].1 == CLASSIC { 25 } else { self.all[at].0 }
    }

    fn species(&self, at: usize) -> Option<&Species> {
        self.species.get((self.number(at) as usize).checked_sub(1)?)
    }

    /// How one looks that is not collected: a silhouette, unless there is nothing to collect.
    fn hidden(&self, at: usize) -> impl Iterator<Item = u32> + '_ {
        let color = sprite::creative();
        stored(&self.shapes, self.all[at].0).map(move |p| if p == 0 || color { p } else { 0xff5c_646e })
    }

    /// Draw a small picture of a Pokémon, or its silhouette if it is not collected.
    fn picture(&mut self, at: usize, px: &mut [u32], size: (i32, i32), corner: (i32, i32), zoom: i32) {
        let name = &self.all[at].1;
        if self.own.contains_key(name) {
            let art = self.pictures.entry(name.clone()).or_insert_with(|| sprite::thumb(&sprite::packs_dir().join(name)).ok());
            if let Some(f) = art {
                stamp(px, size, corner, zoom, THUMB, f.px.iter().copied());
            }
        } else if self.has_shape[at] {
            stamp(px, size, corner, zoom, THUMB, self.hidden(at));
        }
    }
}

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
                (w!("tagalong_dex"), wndproc as unsafe extern "system" fn(_, _, _, _) -> _, pokeball_icon(SM_CXICON)),
                (w!("tagalong_grid"), grid_wndproc, null_mut()),
            ] {
                RegisterClassW(&WNDCLASSW {
                    style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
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
        let mut r = RECT { left: 0, top: 0, right: tile(dpi).0 * 6 + GetSystemMetricsForDpi(SM_CXVSCROLL, dpi as u32) + SIDE * dpi / 96, bottom: 690 * dpi / 96 };
        AdjustWindowRectExForDpi(&mut r, WS_OVERLAPPEDWINDOW, 0, WS_EX_APPWINDOW, dpi as u32);
        let mut screen: RECT = zeroed();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut screen).cast(), 0);
        let height = (r.bottom - r.top).min(screen.bottom - screen.top);
        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW, w!("tagalong_dex"), w!("Pok\u{e9}dex"), WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT, CW_USEDEFAULT, r.right - r.left, height, host, null_mut(), inst, null(),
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
        let buttons = std::array::from_fn(|i| child(w!("BUTTON"), w!(""), BS_OWNERDRAW as u32, ID_FILTER + i as i32));
        let grid = child(w!("tagalong_grid"), w!("Pok\u{e9}mon"), WS_VSCROLL, 0);
        let action = child(w!("BUTTON"), w!(""), BS_OWNERDRAW as u32, ID_ACTION);
        let bag = child(w!("BUTTON"), w!(""), BS_OWNERDRAW as u32, ID_BAG);
        if sprite::creative() {
            ShowWindow(bag, SW_HIDE);
        }
        SetWindowTheme(grid, w!("DarkMode_Explorer"), null());

        let shapes = sprite::pictures();
        let mut all: Vec<(u32, String)> = sprite::names().into_iter()
            .filter(|n| pokedex::lookup(n).is_none_or(|p| p.1 != *n))
            .map(|n| (0, n))
            .collect();
        all.extend(pokedex::search(""));
        let has_shape = all.iter().map(|(id, _)| *id > 0 && stored(&shapes, *id).any(|p| p != 0)).collect();
        DEX.set(Some(Dex {
            hwnd, grid, edit, buttons, action, bag,
            font: null_mut(),
            species: wild::all_species(),
            list: Vec::new(),
            filter: [0; 4],
            own: HashMap::new(),
            out: Vec::new(),
            pictures: HashMap::new(),
            all, shapes, has_shape,
            shown: 0,
            show_reel: None,
            started: Instant::now(),
            links: Vec::new(),
            scroll: 0,
            note: if sprite::creative() { CREATIVE_HINT.to_owned() } else { event().map_or(HINT.to_owned(), |e| e.news()) },
            tracked: None,
        }));
        use_font(dpi);
        reload();
        // Start with a pet that is out.
        let first = with_dex(|d| d.all.iter().position(|(_, n)| d.out.first() == Some(n)));
        look_at(first.flatten().unwrap_or(0));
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

/// The collection or the party changed. Safe to call while the party is in use.
pub fn refresh() {
    let hwnd = window();
    if !hwnd.is_null() {
        unsafe { PostMessageW(hwnd, WM_RELOAD, 0, 0) };
    }
}

fn reload() {
    let out = with_app(|a| {
        a.save_xp();
        a.names_out()
    }).unwrap_or_default();
    let Some((shown, bag)) = with_dex(|d| {
        d.out = out;
        d.own = sprite::names().into_iter()
            .map(|n| {
                let since = std::fs::metadata(sprite::packs_dir().join(&n)).and_then(|m| m.created());
                let own = Own {
                    xp: state::load_xp(&n),
                    shiny: state::is_shiny(&n),
                    mega: sprite::mega_dir(&n).join("AnimData.xml").is_file(),
                    since: since.unwrap_or(SystemTime::UNIX_EPOCH),
                };
                (n, own)
            })
            .collect();
        d.pictures.clear();
        d.tracked = sprite::tracked();
        (d.shown, d.bag)
    }) else { return };
    let things: u32 = items::all().iter().map(|i| i.1).sum();
    unsafe { SetWindowTextW(bag, wide(&format!("Bag ({things})")).as_ptr()) };
    look_at(shown);
    search();
}

/// Apply the search box and the filters.
fn search() {
    let Some((edit, buttons, filter)) = with_dex(|d| (d.edit, d.buttons, d.filter)) else { return };
    let query = text_of(edit).trim().to_lowercase();
    with_dex(|d| {
        d.list = (0..d.all.len())
            .filter(|&i| {
                let (id, name) = &d.all[i];
                (name.to_lowercase().contains(&query) || id.to_string() == query)
                    && passes(&d.filter, *id, name, d.species(i), d.own.get(name))
            })
            .collect();
        let (all, own) = (&d.all, &d.own);
        let of = |i: &usize| own.get(&all[*i].1);
        match d.filter[SORT] {
            1 => d.list.sort_by_key(|i| Reverse(of(i).map(|o| o.since))),
            2 => d.list.sort_by_key(|i| Reverse(of(i).map(|o| o.xp))),
            _ => {}
        }
    });
    for (i, button) in buttons.into_iter().enumerate() {
        unsafe { SetWindowTextW(button, wide(choices(i)[filter[i]]).as_ptr()) };
    }
    scroll_to(|d| d.scroll);
}

/// The user changed the search or a filter: start again from the top.
fn search_anew() {
    with_dex(|d| d.scroll = 0);
    search();
    if let Some(Some(first)) = with_dex(|d| (!d.list.contains(&d.shown)).then(|| d.list.first().copied()).flatten()) {
        look_at(first);
    }
}

fn text_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 64];
    let len = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..len as usize])
}

/// Show one in the panel.
fn look_at(at: usize) {
    let Some((hwnd, grid, button, action)) = with_dex(|d| {
        d.shown = at;
        d.started = Instant::now();
        let name = &d.all[at].1;
        let owned = d.own.contains_key(name);
        d.show_reel = owned.then(|| sprite::load_dir(&sprite::packs_dir().join(name), 1).ok()).flatten().map(|pet| {
            let [_, walk, idle, _] = pet.anims;
            // Stand for about two seconds between tricks.
            let once: u32 = idle.frames.iter().map(|f| f.1).sum();
            let stand = || idle.frames.iter().cycle().take(idle.frames.len() * (2000 / once.max(1)).max(1) as usize).cloned();
            // Some tricks end in a position it stays in for a minute.
            let short = |(f, ms): &(Frame, u32)| (f.clone(), (*ms).min(1500));
            let frames = [walk].iter().chain(&pet.emotes).flat_map(|trick| stand().chain(trick.frames.iter().map(short))).collect();
            Anim { frames }
        });
        let action = match owned {
            true if d.out.contains(name) => "Send home",
            true => "Bring out",
            _ if sprite::creative() && d.has_shape[at] => "Bring out",
            _ if d.tracked.as_ref() == Some(name) => "Stop tracking",
            _ if d.has_shape[at] => "Track",
            _ => "No sprite yet",
        };
        (d.hwnd, d.grid, d.action, action)
    }) else { return };
    unsafe {
        SetWindowTextW(button, wide(action).as_ptr());
        InvalidateRect(button, null(), FALSE);
        InvalidateRect(grid, null(), FALSE);
        InvalidateRect(hwnd, null(), FALSE);
        SetTimer(hwnd, 1, 10, None);
    }
}

/// Scroll the shown one into view.
fn reveal() {
    let Some(grid) = with_dex(|d| d.grid) else { return };
    let (w, h, dpi) = client(grid);
    let th = tile(dpi).1;
    scroll_to(|d| match d.list.iter().position(|at| *at == d.shown) {
        Some(i) => {
            let top = i as i32 / columns(w, dpi) * th;
            d.scroll.min(top).max(top + th - h)
        }
        None => d.scroll,
    });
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

unsafe fn use_font(dpi: i32) {
    unsafe {
        let font = new_font(15 * dpi / 96, FW_NORMAL);
        let Some((edit, old)) = with_dex(|d| (d.edit, std::mem::replace(&mut d.font, font))) else { return };
        SendMessageW(edit, WM_SETFONT, font as _, 1);
        DeleteObject(old);
    }
}

unsafe fn layout() {
    let Some((hwnd, grid, edit, buttons, action, bag)) = with_dex(|d| (d.hwnd, d.grid, d.edit, d.buttons, d.action, d.bag)) else { return };
    let (w, h, dpi) = client(hwnd);
    let s = |n: i32| n * dpi / 96;
    let (top, bottom) = (s(HEADER + PARTY_ROW), h - s(FOOTER));
    unsafe {
        MoveWindow(edit, s(76), s(18), s(166), s(22), TRUE);
        for (i, button) in buttons.into_iter().enumerate() {
            MoveWindow(button, s(262 + 122 * i as i32), s(12), s(114), s(32), TRUE);
        }
        MoveWindow(grid, 0, top, (w - s(SIDE)).max(0), (bottom - top).max(0), TRUE);
        let beside = if sprite::creative() { 0 } else { 100 };
        MoveWindow(action, w - s(SIDE - 14), bottom - s(44), s(SIDE - 28 - beside), s(34), TRUE);
        MoveWindow(bag, w - s(14 + 94), bottom - s(44), s(94), s(34), TRUE);
    }
    scroll_by(0);
}

/// Bring the shown one out, send it home, or start or stop tracking it.
fn activate() {
    let Some((name, owned, has_shape, night)) = with_dex(|d| {
        let name = d.all[d.shown].1.clone();
        let night = d.species(d.shown).is_some_and(|s| s.only_at_night());
        (name.clone(), d.own.contains_key(&name), d.has_shape[d.shown], night)
    }) else { return };
    let text = if sprite::creative() && (owned || has_shape) {
        let Some(Ok(text) | Err(text)) = with_app(|a| a.pick(&name)) else { return };
        text
    } else if owned {
        let Some(Ok(text) | Err(text)) = with_app(|a| a.toggle(&name)) else { return };
        text
    } else if with_dex(|d| d.tracked.as_ref() == Some(&name)) == Some(true) {
        sprite::track(None);
        format!("You stopped tracking {name}.")
    } else if has_shape {
        sprite::track(Some(&name));
        format!("Tracking {name}: about half of the wild Pok\u{e9}mon will be this one{}.", if night { ", at night" } else { "" })
    } else {
        format!("SpriteCollab has no sprite for {name} yet.")
    };
    tell(&text);
}

/// Let the user choose from one of the filter menus.
unsafe fn choose(filter: usize) {
    let Some((hwnd, button, now)) = with_dex(|d| (d.hwnd, d.buttons[filter], d.filter[filter])) else { return };
    unsafe {
        let menu = CreatePopupMenu();
        for (i, choice) in choices(filter).into_iter().enumerate() {
            AppendMenuW(menu, MF_STRING | if i == now { MF_CHECKED } else { 0 }, i + 1, wide(choice).as_ptr());
        }
        let mut r = zeroed();
        GetWindowRect(button, &mut r);
        let picked = TrackPopupMenu(menu, TPM_RETURNCMD, r.left, r.bottom, 0, hwnd, null()) as usize;
        DestroyMenu(menu);
        if picked > 0 {
            with_dex(|d| d.filter[filter] = picked - 1);
            search_anew();
        }
    }
}

/// Show what is in the bag. Things the shown pet can use can be chosen.
unsafe fn open_bag() {
    let Some((hwnd, button, name, out)) = with_dex(|d| {
        let name = d.all[d.shown].1.clone();
        (d.hwnd, d.bag, name.clone(), d.out.contains(&name))
    }) else { return };
    let (bag, stones) = (items::all(), state::stones(&name));
    unsafe {
        let menu = CreatePopupMenu();
        for (i, (item, n)) in bag.iter().enumerate() {
            let use_it = match *item {
                items::CANDY => Some(format!("give {name} a level")),
                items::ORAN => Some("used when a pet would faint".to_owned()),
                items::RAZZ | items::GREAT | items::ULTRA => Some("right-click a beaten wild one".to_owned()),
                stone => stones.iter().find(|s| s.0 == stone).map(|s| format!("evolve {name} into {}", s.1)),
            };
            let for_pet = *item == items::CANDY || stones.iter().any(|s| s.0 == *item);
            let label = match use_it {
                Some(_) if for_pet && !out => format!("{item} ×{n}: for pets that are out"),
                Some(what) => format!("{item} ×{n}: {what}"),
                None => format!("{item} ×{n}"),
            };
            AppendMenuW(menu, MF_STRING | if for_pet && out { 0 } else { MF_GRAYED }, i + 1, wide(&label).as_ptr());
        }
        if bag.is_empty() {
            AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, w!("Empty. Beaten wild Pokémon drop things."));
        }
        let mut r = zeroed();
        GetWindowRect(button, &mut r);
        let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTALIGN | TPM_BOTTOMALIGN, r.right, r.top, 0, hwnd, null()) as usize;
        DestroyMenu(menu);
        if picked > 0 && let Some(Some(answer)) = with_app(|a| a.use_item(&name, bag[picked - 1].0)) {
            tell(&answer);
        }
    }
    refresh();
}

/// The Pokémon whose picture around the grid is at this point.
fn link(p: POINT) -> Option<usize> {
    with_dex(|d| d.links.iter().find(|(r, _)| unsafe { PtInRect(r, p) } != 0).map(|l| l.1)).flatten()
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_COMMAND => match ((wp & 0xffff) as i32, (wp >> 16) as u32) {
                (ID_EDIT, EN_CHANGE) => search_anew(),
                (ID_ACTION, BN_CLICKED) => activate(),
                (ID_BAG, BN_CLICKED) => open_bag(),
                (id @ ID_FILTER..=213, BN_CLICKED) => choose((id - ID_FILTER) as usize),
                (IDOK, _) => {
                    let focus = GetFocus();
                    if GetDlgCtrlID(focus) >= ID_FILTER {
                        SendMessageW(focus, BM_CLICK, 0, 0);
                    } else if with_dex(|d| !d.list.is_empty()) == Some(true) {
                        activate();
                    }
                }
                (IDCANCEL, _) => { DestroyWindow(hwnd); }
                _ => {}
            },
            WM_RELOAD => reload(),
            // Levels may have changed since it was last looked at.
            WM_ACTIVATE => if wp & 0xffff != 0 { refresh() },
            WM_TIMER => {
                let next = with_dex(|d| {
                    let reel = d.show_reel.as_ref().filter(|r| r.frames.len() > 1)?;
                    Some(reel.at(d.started.elapsed().as_millis() as u32).1)
                }).flatten();
                match next {
                    Some(_) if IsIconic(hwnd) != 0 => { SetTimer(hwnd, 1, 1000, None); }
                    Some(ms) => {
                        let (w, h, dpi) = client(hwnd);
                        let dc = GetDC(hwnd);
                        with_dex(|d| draw_art(dc, d, art_box(w, h, dpi), dpi));
                        ReleaseDC(hwnd, dc);
                        SetTimer(hwnd, 1, ms.max(10), None);
                    }
                    None => { KillTimer(hwnd, 1); }
                }
            }
            WM_LBUTTONDOWN => if let Some(at) = link(POINT { x: lp as i16 as i32, y: (lp >> 16) as i16 as i32 }) {
                look_at(at);
                reveal();
            },
            WM_SETCURSOR if wp as HWND == hwnd && lp as u32 & 0xffff == HTCLIENT => {
                let mut p = zeroed();
                GetCursorPos(&mut p);
                ScreenToClient(hwnd, &mut p);
                SetCursor(LoadCursorW(null_mut(), if link(p).is_some() { IDC_HAND } else { IDC_ARROW }));
                return 1;
            }
            WM_SIZE => layout(),
            WM_GETMINMAXINFO => {
                let dpi = GetDpiForWindow(hwnd) as i32;
                (*(lp as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: 780 * dpi / 96, y: 420 * dpi / 96 };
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
                let filter = (item.CtlID as i32 - ID_FILTER) as usize;
                let size = |n: i32| n * GetDpiForWindow(hwnd) as i32 / 96;
                let text = text_of(item.hwndItem);
                // The main button, and filters that leave something out, stand out.
                let on = match with_dex(|d| d.filter.get(filter).copied()).flatten() {
                    Some(choice) => choice > 0,
                    None => item.CtlID as i32 == ID_ACTION && text != "No sprite yet",
                };
                let (back, front) = if on { (ACCENT, BACK) } else { (PANEL, TEXT) };
                let mut r = item.rcItem;
                fill(item.hDC, r, if item.itemState & ODS_FOCUS != 0 { TEXT } else { back });
                InflateRect(&mut r, -2, -2);
                fill(item.hDC, r, back);
                if item.CtlID as i32 >= ID_FILTER {
                    r.left += size(8);
                    r.right -= size(8);
                    write(item.hDC, "\u{25be}", r, size(13), FW_NORMAL, front, DT_RIGHT);
                    r.right -= size(12);
                    write(item.hDC, &text, r, size(13), FW_NORMAL, front, DT_LEFT);
                } else {
                    write(item.hDC, &text, r, size(14), FW_SEMIBOLD, front, DT_CENTER);
                }
                return 1;
            }
            WM_PAINT => {
                let mut ps = zeroed();
                let dc = BeginPaint(hwnd, &mut ps);
                let (w, h, dpi) = client(hwnd);
                if w > 0 && h > 0 {
                    let mem = CreateCompatibleDC(dc);
                    let (bitmap, bits) = canvas(mem, w, h);
                    let px = std::slice::from_raw_parts_mut(bits, (w * h) as usize);
                    with_dex(|d| draw_frame(mem, px, d, w, h, dpi));
                    BitBlt(dc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
                    DeleteDC(mem);
                    DeleteObject(bitmap);
                }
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
            (x >= 0 && x / tw < columns(w, dpi)).then(|| with_dex(|d| d.list.get(i as usize).copied())).flatten().flatten()
        };
        match msg {
            WM_PAINT => {
                let mut ps = zeroed();
                let dc = BeginPaint(hwnd, &mut ps);
                if w > 0 && h > 0 {
                    let mem = CreateCompatibleDC(dc);
                    let (bitmap, bits) = canvas(mem, w, h);
                    let px = std::slice::from_raw_parts_mut(bits, (w * h) as usize);
                    with_dex(|d| draw_grid(mem, px, d, GetFocus() == hwnd, w, h, dpi));
                    BitBlt(dc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
                    DeleteDC(mem);
                    DeleteObject(bitmap);
                }
                EndPaint(hwnd, &ps);
            }
            WM_ERASEBKGND => return 1,
            WM_LBUTTONDOWN => {
                SetFocus(hwnd);
                if let Some(at) = hit() { look_at(at) }
            }
            // The first click of the two has chosen it.
            WM_LBUTTONDBLCLK => if hit().is_some() { activate() },
                        WM_SETFOCUS | WM_KILLFOCUS => { InvalidateRect(hwnd, null(), FALSE); }
            WM_GETDLGCODE => return DLGC_WANTARROWS as LRESULT,
            WM_KEYDOWN => {
                let Some((at, count)) = with_dex(|d| (d.list.iter().position(|at| *at == d.shown).map_or(-1, |i| i as i32), d.list.len() as i32)) else { return 0 };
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
                    VK_SPACE => { activate(); return 0; }
                    _ => return 0,
                };
                if let Some(Some(at)) = with_dex(|d| d.list.get(to.clamp(0, (count - 1).max(0)) as usize).copied()) {
                    look_at(at);
                    reveal();
                }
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

/// The panel on the right, above its button.
fn panel_box(w: i32, h: i32, dpi: i32) -> RECT {
    let s = |n: i32| n * dpi / 96;
    RECT { left: w - s(SIDE - 14), top: s(HEADER + PARTY_ROW), right: w - s(14), bottom: h - s(FOOTER + 52) }
}

/// The large picture at the top of the panel takes the height that the rest leaves free.
fn art_box(w: i32, h: i32, dpi: i32) -> RECT {
    let r = panel_box(w, h, dpi);
    RECT { bottom: r.top + (r.bottom - r.top - 366 * dpi / 96).clamp(80 * dpi / 96, 200 * dpi / 96), ..r }
}

/// The large picture. It moves, so this is drawn apart from the rest.
unsafe fn draw_art(dc: HDC, d: &Dex, r: RECT, dpi: i32) {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    unsafe {
        let mem = CreateCompatibleDC(dc);
        let (bitmap, bits) = canvas(mem, w, h);
        fill(mem, RECT { left: 0, top: 0, right: w, bottom: h }, BACK);
        GdiFlush();
        let px = std::slice::from_raw_parts_mut(bits, (w * h) as usize);
        // `tall` is how much of the picture has to fit.
        let mut place = |fw: usize, fh: usize, tall: usize, art: &mut dyn Iterator<Item = u32>| {
            let (fw, fh) = (fw as i32, fh as i32);
            let zoom = (h / tall.max(1) as i32).clamp(1, zoom(dpi) * 2);
            stamp(px, (w, h), ((w - fw * zoom) / 2, h - fh * zoom), zoom, fw as usize, art);
        };
        if let Some(reel) = &d.show_reel {
            let f = &reel.frames[reel.at(d.started.elapsed().as_millis() as u32).0].0;
            // Room for the first one, where it just stands, and some more for jumping.
            let stand = &reel.frames[0].0;
            let above = stand.px.iter().position(|p| *p != 0).unwrap_or(0) / stand.w;
            place(f.w, f.h, (stand.h - above) * 5 / 4, &mut f.px.iter().copied());
        } else if d.has_shape[d.shown] {
            place(THUMB, THUMB, THUMB, &mut d.hidden(d.shown));
        }
        BitBlt(dc, r.left, r.top, w, h, mem, 0, 0, SRCCOPY);
        DeleteDC(mem);
        DeleteObject(bitmap);
    }
}

/// Everything around the grid. `px` are the pixels behind `dc`.
unsafe fn draw_frame(dc: HDC, px: &mut [u32], d: &mut Dex, w: i32, h: i32, dpi: i32) {
    let s = |n: i32| n * dpi / 96;
    let rect = |left, top, right, bottom| RECT { left, top, right, bottom };
    let small = (zoom(dpi) / 2).max(1);
    // Pictures come last, once Windows has finished the rest.
    let mut pictures: Vec<(usize, i32, i32)> = Vec::new();
    d.links.clear();
    unsafe {
        fill(dc, rect(0, 0, w, h), BACK);
        fill(dc, rect(s(14), s(12), s(250), s(44)), PANEL);
        write(dc, "Search", rect(s(24), s(12), s(76), s(44)), s(13), FW_NORMAL, DIM, DT_LEFT);

        // The party, then how the collection is going.
        let slot = ((w - s(14 + 150)) / sprite::PARTY as i32).min(s(130));
        for i in 0..sprite::PARTY {
            let left = s(14) + slot * i as i32;
            let r = rect(left, s(HEADER), left + slot - s(6), s(HEADER + PARTY_ROW - 8));
            fill(dc, r, PANEL);
            let Some(at) = d.out.get(i).and_then(|name| d.all.iter().position(|(_, n)| n == name)) else {
                write(dc, "Empty", r, s(11), FW_NORMAL, DIM, DT_CENTER);
                continue;
            };
            let name = &d.all[at].1;
            pictures.push((at, r.left + s(2), r.bottom - s(4) - THUMB as i32 * small));
            let text = r.left + s(4) + THUMB as i32 * small;
            write(dc, name, rect(text, r.top + s(7), r.right - s(2), r.top + s(25)), s(11), FW_SEMIBOLD, TEXT, DT_LEFT);
            let below = if sprite::creative() {
                d.species(at).map_or("", |s| s.types).to_owned()
            } else {
                format!("Lv. {}", d.own.get(name).map_or(1, |o| state::level(o.xp)))
            };
            write(dc, &below, rect(text, r.top + s(25), r.right - s(2), r.top + s(41)), s(11), FW_NORMAL, DIM, DT_LEFT);
            d.links.push((r, at));
        }
        let region = d.filter[REGION];
        let of_region = || d.all.iter().zip(&d.has_shape).filter(|((id, _), _)| *id > 0 && in_region(region, *id));
        let got = of_region().filter(|((_, name), _)| d.own.contains_key(name)).count();
        let all = of_region().filter(|((_, name), shape)| **shape || d.own.contains_key(name)).count();
        let place = if region > 0 { REGIONS[region - 1].0 } else { "collected" };
        let right = |top, bottom| rect(w - s(14 + 144), s(HEADER + top), w - s(14), s(HEADER + bottom));
        let score = if sprite::creative() { "Creative mode".to_owned() } else { format!("{got} / {all} {place}") };
        write(dc, &score, right(4, 26), s(15), FW_SEMIBOLD, ACCENT, DT_RIGHT);
        if let Some(at) = d.tracked.as_ref().and_then(|name| d.all.iter().position(|(_, n)| n == name)) {
            write(dc, &format!("Tracking {}", d.all[at].1), right(26, 44), s(12), FW_NORMAL, TEXT, DT_RIGHT);
            d.links.push((right(26, 44), at));
        }

        draw_panel(dc, d, &mut pictures, w, h, dpi);

        // Short notes leave room for the credit.
        let short = d.note.len() <= HINT.len();
        let split = if short { w - s(290) } else { w - s(14) };
        write(dc, &d.note, rect(s(14), h - s(FOOTER), split, h), s(12), FW_NORMAL, TEXT, DT_LEFT);
        if short {
            write(dc, CREDIT, rect(split, h - s(FOOTER), w - s(14), h), s(11), FW_NORMAL, DIM, DT_RIGHT);
        }
        GdiFlush();
        for (at, left, top) in pictures {
            d.picture(at, px, (w, h), (left, top), small);
        }
        draw_art(dc, d, art_box(w, h, dpi), dpi);
    }
}

/// All about the shown one, below its large picture. In a low window, the last parts are left out.
unsafe fn draw_panel(dc: HDC, d: &mut Dex, pictures: &mut Vec<(usize, i32, i32)>, w: i32, h: i32, dpi: i32) {
    let s = |n: i32| n * dpi / 96;
    let panel = panel_box(w, h, dpi);
    let (left, right) = (panel.left, panel.right);
    let mut y = art_box(w, h, dpi).bottom + s(6);
    // A part that many pixels high, if there is still room.
    let mut part = |height: i32| {
        let r = RECT { left, top: y, right, bottom: y + s(height) };
        y = r.bottom;
        (r.bottom <= panel.bottom).then_some(r)
    };
    let (id, name) = (d.number(d.shown), d.all[d.shown].1.clone());
    let own = d.own.get(&name);
    let species = d.species(d.shown);
    let chip = |r: &RECT, i: usize, top: i32, kind: &str| unsafe {
        let left = r.left + s(61) * i as i32;
        let r = RECT { left, top, right: left + s(57), bottom: top + s(18) };
        let (back, front) = type_colors(kind);
        fill(dc, r, back);
        write(dc, kind, r, s(11), FW_SEMIBOLD, front, DT_CENTER);
    };
    unsafe {
        if let Some(r) = part(28) {
            write(dc, &name, RECT { right: r.right - s(48), ..r }, s(20), FW_SEMIBOLD, TEXT, DT_LEFT);
            if id > 0 {
                write(dc, &format!("#{id:04}"), r, s(12), FW_NORMAL, DIM, DT_RIGHT);
            }
        }
        if let Some(species) = species && let Some(r) = part(24) {
            species.types.split('/').enumerate().for_each(|(i, t)| chip(&r, i, r.top + s(2), t));
            if name == CLASSIC {
                write(dc, "Special edition", r, s(12), FW_SEMIBOLD, ACCENT, DT_RIGHT);
            }
        }
        if !sprite::creative() && let Some(r) = part(38) {
            let (one, two) = (RECT { bottom: r.top + s(20), ..r }, RECT { top: r.top + s(18), ..r });
            match (own, species) {
                (Some(o), _) => {
                    let (have, need) = state::progress(o.xp);
                    write(dc, &format!("Lv. {}{}", state::level(o.xp), if o.shiny { "   \u{2605} Shiny" } else { "" }), one, s(13), FW_SEMIBOLD, ACCENT, DT_LEFT);
                    write(dc, &format!("{have} / {need} XP"), one, s(12), FW_NORMAL, DIM, DT_RIGHT);
                    bar(dc, RECT { top: r.top + s(23), bottom: r.top + s(28), ..r }, have, need);
                }
                (None, Some(species)) if d.has_shape[d.shown] => {
                    write(dc, &format!("Each ball holds {:.0}% of the time", species.catch_chance() * 100.0), one, s(12), FW_NORMAL, TEXT, DT_LEFT);
                    let when = if species.only_at_night() { "Comes from 8 pm to 6 am" } else { "Comes at any time" };
                    let level = state::evolves_at(&name);
                    let from = if level > 0 { format!(", Lv. {level} or higher") } else { String::new() };
                    write(dc, &format!("{when}{from}"), two, s(12), FW_NORMAL, DIM, DT_LEFT);
                }
                _ => {}
            }
        }
        if let Some(species) = species {
            if let Some(r) = part(66) {
                write(dc, "Weak to", RECT { bottom: r.top + s(18), ..r }, s(12), FW_NORMAL, DIM, DT_LEFT);
                for (i, t) in species.weaknesses().into_iter().enumerate() {
                    chip(&r, i % 4, r.top + s(20 + 21 * (i as i32 / 4)), t);
                }
            }
            if let Some(r) = part(106) {
                for (i, label) in ["HP", "Attack", "Defense", "Sp. Atk", "Sp. Def", "Speed"].into_iter().enumerate() {
                    let top = r.top + s(17) * i as i32;
                    let row = RECT { top, bottom: top + s(17), ..r };
                    write(dc, label, row, s(12), FW_NORMAL, DIM, DT_LEFT);
                    write(dc, &species.stats[i].to_string(), RECT { right: r.left + s(84), ..row }, s(12), FW_NORMAL, TEXT, DT_RIGHT);
                    // Few go above 160.
                    bar(dc, RECT { left: r.left + s(94), top: top + s(6), bottom: top + s(11), ..r }, species.stats[i].min(160), 160);
                }
            }
        }
        let line = state::evolution_line(&name);
        let mega = state::mega(&name);
        if line.len() > 1 && let Some(r) = part(82) {
            let cell = (right - left) / 3;
            for (i, (stage, how)) in line.iter().enumerate() {
                let Some(at) = d.all.iter().position(|(_, n)| n == stage) else { continue };
                let r = RECT { left: r.left + cell * i as i32, right: r.left + cell * (i as i32 + 1), ..r };
                let art = THUMB as i32 * (zoom(dpi) / 2).max(1);
                pictures.push((at, r.left + (cell - art) / 2, r.bottom - s(32) - art));
                let here = at == d.shown;
                write(dc, stage, RECT { top: r.bottom - s(32), bottom: r.bottom - s(17), ..r }, s(11), if here { FW_SEMIBOLD } else { FW_NORMAL }, if here { TEXT } else { DIM }, DT_CENTER);
                if !how.is_empty() {
                    write(dc, how, RECT { top: r.bottom - s(18), bottom: r.bottom - s(4), ..r }, s(11), FW_NORMAL, DIM, DT_CENTER);
                }
                d.links.push((r, at));
            }
        }
        let stones: Vec<_> = state::stones(&name).iter().map(|s| s.0.trim_end_matches(" Stone")).collect();
        if !stones.is_empty() && let Some(r) = part(18) {
            let text = if stones.len() > 2 { format!("{} different stones make it evolve", stones.len()) } else { format!("Evolves by stone: {}", stones.join(" or ")) };
            write(dc, &text, r, s(12), FW_NORMAL, DIM, DT_LEFT);
        }
        if let Some(mega) = mega && let Some(r) = part(18) {
            let done = d.own.get(&name).is_some_and(|o| o.mega);
            let ready = sprite::creative() || d.own.get(&name).is_some_and(|o| state::level(o.xp) >= state::MEGA_LEVEL);
            let text = if ready { format!("{}: right-click it on the taskbar", mega.title) } else { format!("{} from Lv. {}", mega.title, state::MEGA_LEVEL) };
            write(dc, &text, r, s(12), FW_NORMAL, if done { ACCENT } else { DIM }, DT_LEFT);
        }
    }
}

unsafe fn bar(dc: HDC, r: RECT, part: u32, all: u32) {
    unsafe {
        fill(dc, r, PANEL);
        fill(dc, RECT { right: r.left + (r.right - r.left) * part as i32 / all.max(1) as i32, ..r }, ACCENT);
    }
}

/// The usual colour of a type, and one for text on it, as Windows writes colours.
fn type_colors(kind: &str) -> (u32, u32) {
    const COLORS: [u32; 18] = [
        0x9fa19f, 0xff8000, 0x81b9ef, 0x9141cb, 0x915121, 0xafa981, 0x91a119, 0x704170, 0x60a1b8,
        0xe62829, 0x2980ef, 0x3fa129, 0xfac000, 0xef4179, 0x3dcef3, 0x5060e1, 0x624d4e, 0xef70ef,
    ];
    let rgb = COLORS[wild::types().position(|t| t == kind).unwrap_or(0)];
    let (r, g, b) = (rgb >> 16, rgb >> 8 & 255, rgb & 255);
    (b << 16 | g << 8 | r, if r * 3 + g * 6 + b > 1300 { BACK } else { 0xffffff })
}

/// `px` are the pixels behind `dc`.
unsafe fn draw_grid(dc: HDC, px: &mut [u32], d: &mut Dex, focused: bool, w: i32, h: i32, dpi: i32) {
    let s = |n: i32| n * dpi / 96;
    let (tw, th) = tile(dpi);
    let cols = columns(w, dpi);
    let first = d.scroll / th * cols;
    let seen: Vec<(usize, RECT)> = (first..(first + (h / th + 2) * cols).min(d.list.len() as i32))
        .map(|i| {
            let (left, top) = (i % cols * tw, i / cols * th - d.scroll);
            (d.list[i as usize], RECT { left, top, right: left + tw, bottom: top + th })
        })
        .collect();
    unsafe {
        fill(dc, RECT { left: 0, top: 0, right: w, bottom: h }, BACK);
        if d.list.is_empty() {
            write(dc, "Nothing matches. Change the search or the filters.", RECT { left: 0, top: 0, right: w, bottom: h }, s(14), FW_NORMAL, DIM, DT_CENTER);
        }
        for (at, r) in &seen {
            if *at == d.shown {
                if focused {
                    fill(dc, *r, TEXT);
                }
                fill(dc, RECT { left: r.left + 2, top: r.top + 2, right: r.right - 2, bottom: r.bottom - 2 }, PANEL);
            }
            if d.out.contains(&d.all[*at].1) {
                fill(dc, RECT { left: r.left + s(10), top: r.bottom - s(6), right: r.right - s(10), bottom: r.bottom - s(3) }, ACCENT);
            }
        }
        GdiFlush();
    }
    for (at, r) in &seen {
        d.picture(*at, px, (w, h), (r.left + s(10), r.top + s(14)), zoom(dpi));
    }
    for (at, r) in &seen {
        let (id, name) = (d.number(*at), &d.all[*at].1);
        let own = d.own.get(name);
        let line = |top, bottom| RECT { left: r.left + s(4), top: r.bottom - s(top), right: r.right - s(4), bottom: r.bottom - s(bottom) };
        let lit = own.is_some() || sprite::creative() && d.has_shape[*at];
        let below = match own {
            Some(o) if sprite::creative() => format!("{}#{id:04}", if o.shiny { "\u{2605} " } else { "" }),
            Some(o) => format!("{}Lv. {}", if o.shiny { "\u{2605} " } else { "" }, state::level(o.xp)),
            None if d.tracked.as_ref() == Some(name) => "Tracking".to_owned(),
            None if d.has_shape[*at] => format!("#{id:04}"),
            None => "No sprite yet".to_owned(),
        };
        unsafe {
            let corner = RECT { left: r.left, top: r.top + s(1), right: r.right - s(6), bottom: r.top + s(14) };
            if name == CLASSIC {
                write(dc, "Classic", corner, s(10), FW_SEMIBOLD, ACCENT, DT_RIGHT);
            }
            if let Some(mega) = state::mega(name) {
                let color = if own.is_some_and(|o| o.mega) { ACCENT } else { DIM };
                write(dc, if mega.is_primal() { "Primal" } else { "Mega" }, corner, s(10), FW_SEMIBOLD, color, DT_RIGHT);
            }
            // The label says the rest, because the whole name does not fit.
            let short = if name == CLASSIC { "Pikachu" } else { name };
            write(dc, short, line(39, 23), s(12), if own.is_some() { FW_SEMIBOLD } else { FW_NORMAL }, if lit { TEXT } else { DIM }, DT_CENTER);
            write(dc, &below, line(23, 8), s(11), FW_NORMAL, if own.is_some_and(|o| o.shiny) || d.tracked.as_ref() == Some(name) { ACCENT } else { DIM }, DT_CENTER);
        }
    }
}

/// The pixels of one Pokémon in the built-in sheet.
fn stored(shapes: &Frame, id: u32) -> impl Iterator<Item = u32> + '_ {
    let at = id as usize - 1;
    let (left, top) = (at % PICTURES_ACROSS * THUMB, at / PICTURES_ACROSS * THUMB);
    (0..THUMB * THUMB).map(move |i| shapes.px[(top + i / THUMB) * shapes.w + left + i % THUMB])
}

/// Draw a picture `across` pixels wide enlarged, over what is already there. Parts outside are skipped.
fn stamp(px: &mut [u32], (w, h): (i32, i32), (left, top): (i32, i32), zoom: i32, across: usize, art: impl Iterator<Item = u32>) {
    for (i, p) in art.enumerate().filter(|(_, p)| *p != 0) {
        let (ax, ay) = ((i % across) as i32, (i / across) as i32);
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
        stamp(&mut px, (4, 3), (-1, 0), 2, THUMB, art.into_iter());
        assert_eq!(px[..4], [0xff_0000, 0x07_0787, 0x07_0787, 0x10_1010]);
        assert_eq!(px[4..8], px[..4].to_vec()[..]);
        assert_eq!(px[8..], [0x10_1010; 4]);
    }

    #[test]
    fn filters_leave_out_the_rest() {
        let species = wild::all_species();
        let own = |shiny| Own { xp: 0, shiny, mega: false, since: SystemTime::UNIX_EPOCH };
        let fire = choices(TYPE).iter().position(|t| *t == "Fire").unwrap();
        let charizard = |filter, own: Option<&Own>| passes(&filter, 6, "Charizard", species.get(5), own);
        assert!(charizard([0; 4], None) && charizard([4, fire, 1, 0], None));
        assert!(charizard([1, 0, 0, 0], Some(&own(false))) && !charizard([1, 0, 0, 0], None));
        assert!(charizard([3, 0, 0, 0], Some(&own(true))) && !charizard([3, 0, 0, 0], Some(&own(false))));
        assert!(!charizard([2, 0, 0, 0], Some(&own(false))) && !charizard([0, 0, 2, 0], None) && !charizard([0, 1, 0, 0], None));
        // The user's own pets have no region or type.
        assert!(passes(&[0; 4], 0, "Blob", None, None) && !passes(&[0, 0, 1, 0], 0, "Blob", None, None));
        assert!(in_region(1, 151) && in_region(2, 152) && in_region(9, 1025));
    }

    #[test]
    fn pikachu_is_yellow_in_the_built_in_sheet() {
        let shapes = sprite::pictures();
        let solid: Vec<u32> = stored(&shapes, 25).filter(|p| *p != 0).collect();
        let yellow = solid.iter().filter(|p| **p >> 16 & 255 > 200 && **p >> 8 & 255 > 150 && **p & 255 < 120).count();
        assert!(yellow * 3 > solid.len() && solid.len() < THUMB * THUMB);
        assert_eq!(stored(&shapes, 1025).count(), THUMB * THUMB);
    }
}

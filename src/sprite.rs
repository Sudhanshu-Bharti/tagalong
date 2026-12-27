//! Turns built-in art or a sprite pack folder into ready-to-show frames.
//!
//! A pack is a folder in `~/.tagalong/pets` holding `AnimData.xml` and one `<Name>-Anim.png` sheet
//! per animation: frames run across, facing directions run down.

use std::{fs, io::BufReader, path::{Path, PathBuf}, sync::LazyLock};

/// Premultiplied 0xAARRGGBB pixels.
#[derive(Clone, PartialEq, Debug)]
pub struct Frame {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
}

impl Frame {
    pub fn new(w: usize, h: usize) -> Self {
        Frame { w, h, px: vec![0; w * h] }
    }

    /// `scale` times as wide and high.
    pub fn enlarged(&self, scale: usize) -> Self {
        let mut out = Frame::new(self.w * scale, self.h * scale);
        for (y, row) in self.px.chunks_exact(self.w).enumerate() {
            let start = y * scale * out.w;
            for (to, p) in out.px[start..][..out.w].chunks_exact_mut(scale).zip(row) {
                to.fill(*p);
            }
            for n in 1..scale {
                out.px.copy_within(start..start + out.w, start + n * out.w);
            }
        }
        out
    }

    fn mirrored(&self) -> Self {
        let mut f = self.clone();
        f.px.chunks_mut(f.w).for_each(|row| row.reverse());
        f
    }
}

/// Frames with how long each one shows, in milliseconds.
#[derive(Clone, Debug)]
pub struct Anim {
    pub frames: Vec<(Frame, u32)>,
}

impl Anim {
    /// The frame showing `ms` into the loop, and the time until the next one.
    pub fn at(&self, ms: u32) -> (usize, u32) {
        let mut left = ms % self.frames.iter().map(|f| f.1).sum::<u32>();
        for (i, (_, len)) in self.frames.iter().enumerate() {
            if left < *len {
                return (i, len - left);
            }
            left -= len;
        }
        unreachable!("left is below the total length")
    }
}

pub struct RawPet {
    /// `None` mirrors `walk_right`.
    pub walk_left: Option<Anim>,
    pub walk_right: Anim,
    pub idle: Anim,
    pub sleep: Anim,
    pub emotes: Vec<(&'static str, Anim)>,
    pub looks: Vec<Anim>,
}

/// Every frame has the same size, with the feet on the bottom row.
pub struct Pet {
    /// The size on screen. Frames are `scale` times smaller, which saves a lot of memory.
    pub w: usize,
    pub h: usize,
    pub scale: usize,
    /// [0..4] indexed by core `brain::Pose` variants.
    pub anims: [Anim; 4],
    /// Everything else it can do.
    pub emotes: Vec<Anim>,
    /// The name of each emote, and how long it takes in ms.
    pub tricks: Vec<(&'static str, u32)>,
    /// Standing still, turned left, half left, half right and right. Empty without art for that.
    pub looks: Vec<Anim>,
}

impl Pet {
    /// Only its shape: dark, with a light edge that shows on any background, one screen pixel wide.
    pub fn shadow(&mut self) {
        for (f, _) in self.anims.iter_mut().chain(&mut self.emotes).chain(&mut self.looks).flat_map(|a| &mut a.frames) {
            let old = f.enlarged(self.scale);
            *f = old.clone();
            let solid = |x: usize, y: usize| x < old.w && y < old.h && old.px[y * old.w + x] >> 24 > 127;
            for (i, p) in f.px.iter_mut().enumerate() {
                let (x, y) = (i % old.w, i / old.w);
                // Below 0 wraps around to far outside.
                let inside = solid(x.wrapping_sub(1), y) && solid(x + 1, y) && solid(x, y.wrapping_sub(1)) && (solid(x, y + 1) || y + 1 == old.h);
                *p = if !solid(x, y) { 0 } else if inside { 0xff2a_2632 } else { 0xffa8_a4b8 };
            }
        }
        self.scale = 1;
    }
}

impl RawPet {
    pub fn finish(self, scale: usize) -> Pet {
        let left = self.walk_left.unwrap_or_else(|| Anim {
            frames: self.walk_right.frames.iter().map(|(f, ms)| (f.mirrored(), *ms)).collect(),
        });
        let mut all: Vec<Anim> = vec![left, self.walk_right, self.idle, self.sleep];
        let tricks = self.emotes.iter().map(|(name, a)| (*name, a.frames.iter().map(|f| f.1).sum())).collect();
        all.extend(self.looks);
        let looks = all.len();
        all.extend(self.emotes.into_iter().map(|e| e.1));

        // Trim padding, but keep each frame's centre column so poses do not jump sideways.
        let boxes: Vec<Bounds> = all.iter().map(|a| bounds(a)).collect();
        let half = boxes.iter().map(|b| b.half).max().unwrap().max(1);
        let h = boxes.iter().map(|b| b.bottom - b.top).max().unwrap().max(1);
        for (anim, b) in all.iter_mut().zip(&boxes) {
            for (f, _) in &mut anim.frames {
                let mut out = Frame::new(half * 2, h);
                for (i, px) in out.px.iter_mut().enumerate() {
                    let (x, y) = (i % out.w, i / out.w);
                    let sx = (x + f.w / 2).checked_sub(half);
                    let sy = (y + b.bottom).checked_sub(h);
                    if let (Some(sx), Some(sy)) = (sx, sy)
                        && sx < f.w
                    {
                        *px = f.px[sy * f.w + sx];
                    }
                }
                *f = out;
            }
            // Holding a picture as one long frame saves waking up to redraw the same thing.
            anim.frames.dedup_by(|next, held| {
                let same = next.0 == held.0;
                if same { held.1 += next.1; }
                same
            });
        }
        let emotes = all.split_off(looks);
        let looks = all.split_off(4);
        let Ok(anims) = all.try_into() else { unreachable!("four are left") };
        Pet { w: half * 2 * scale, h: h * scale, scale, anims, emotes, tricks, looks }
    }
}

struct Bounds {
    half: usize,
    top: usize,
    bottom: usize,
}

fn bounds(anim: &Anim) -> Bounds {
    let mut b = Bounds { half: 0, top: usize::MAX, bottom: 0 };
    for (f, _) in &anim.frames {
        for (i, _) in f.px.iter().enumerate().filter(|(_, p)| **p != 0) {
            let (x, y, c) = (i % f.w, i / f.w, f.w / 2);
            b.half = b.half.max(if x >= c { x - c + 1 } else { c - x });
            b.top = b.top.min(y);
            b.bottom = b.bottom.max(y + 1);
        }
    }
    b.top = b.top.min(b.bottom);
    b
}

fn base() -> PathBuf {
    std::env::home_dir().unwrap_or_default().join(".tagalong")
}

/// Where creative mode keeps its own pets and party, apart from those of the game.
fn creative_dir() -> PathBuf {
    base().join("creative")
}

fn home() -> PathBuf {
    if creative() { creative_dir() } else { base() }
}

/// In creative mode there is no game: any Pokémon can come out, without catching it. The mode never
/// changes while the program runs.
pub fn creative() -> bool {
    // Tests must not depend on the mode of whoever runs them.
    static ON: LazyLock<bool> = LazyLock::new(|| cfg!(not(test)) && creative_dir().join("on").is_file());
    *ON
}

/// Choose the mode for the next start. Creative mode begins with the pets that are out now.
pub fn set_creative(on: bool, out: &[String]) -> std::io::Result<()> {
    switch(&base(), on, out)
}

fn switch(base: &Path, on: bool, out: &[String]) -> std::io::Result<()> {
    let dir = base.join("creative");
    if !on {
        return fs::remove_file(dir.join("on"));
    }
    fs::create_dir_all(dir.join("pets"))?;
    if !dir.join("current").is_file() {
        for name in out {
            let to = dir.join("pets").join(name);
            if !to.is_dir() {
                copy_dir(&base.join("pets").join(name), &to)?;
            }
        }
        fs::write(dir.join("current"), out.join("\n"))?;
    }
    fs::write(dir.join("on"), "")
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let from = entry?.path();
        let to = to.join(from.file_name().unwrap_or_default());
        if from.is_dir() { copy_dir(&from, &to)? } else { fs::copy(&from, &to).map(drop)? }
    }
    Ok(())
}

pub fn packs_dir() -> PathBuf {
    home().join("pets")
}

/// A present for everyone: the round Pikachu of the first games. It never evolves.
pub const CLASSIC: &str = "Classic Pikachu";

macro_rules! classic {
    ($($file:literal,)*) => { [$(($file, include_bytes!(concat!("classic/", $file)).as_slice())),*] };
}

/// The drawings of Pokémon Crystal, Gold and Silver, and faces from Pokémon Yellow. Rows that never show are empty.
const CLASSIC_ART: &[(&str, &[u8])] = &classic![
    "AnimData.xml", "Appeal-Anim.png", "Attack-Anim.png", "Charge-Anim.png", "Cringe-Anim.png",
    "Dance-Anim.png", "DeepBreath-Anim.png", "Eat-Anim.png", "Faint-Anim.png", "HitGround-Anim.png",
    "Hop-Anim.png", "Hurt-Anim.png", "Idle-Anim.png", "Nod-Anim.png", "Pose-Anim.png", "Rotate-Anim.png",
    "Shoot-Anim.png", "Sit-Anim.png", "Sleep-Anim.png", "Wake-Anim.png", "Walk-Anim.png",
    "faces/Determined.png", "faces/Dizzy.png", "faces/Happy.png", "faces/Inspired.png", "faces/Joyous.png",
    "faces/Normal.png", "faces/Pain.png", "faces/Sigh.png", "faces/Surprised.png",
];

/// Put Classic Pikachu with the other pets. True if it was not there yet.
pub fn give_classic() -> bool {
    unpack_classic(&packs_dir().join(CLASSIC)).unwrap_or(false)
}

fn unpack_classic(dir: &Path) -> std::io::Result<bool> {
    if dir.join("AnimData.xml").is_file() {
        return Ok(false);
    }
    fs::create_dir_all(dir.join("faces"))?;
    // AnimData.xml comes last, because a folder counts as a pet once that is there.
    CLASSIC_ART.iter().rev().try_for_each(|(file, data)| fs::write(dir.join(file), data))?;
    Ok(true)
}

/// Holds the sheets of a pet's Mega form.
pub fn mega_dir(name: &str) -> PathBuf {
    packs_dir().join(name).join("mega")
}

/// Holds the art of the wild Pokémon that is here now.
pub fn wild_dir() -> PathBuf {
    home().join("wild")
}

/// A small file next to the pets. Empty if it is missing.
pub fn read(file: &str) -> String {
    fs::read_to_string(home().join(file)).unwrap_or_default()
}

pub fn write(file: &str, text: &str) -> bool {
    fs::write(home().join(file), text).is_ok()
}

/// The Pokémon the user is looking for.
pub fn tracked() -> Option<String> {
    Some(read("tracked").trim().to_owned()).filter(|n| !n.is_empty())
}

pub fn track(name: Option<&str>) {
    let _ = match name {
        Some(name) => fs::write(home().join("tracked"), name),
        None => fs::remove_file(home().join("tracked")),
    };
}

/// Most pets out at once.
pub const PARTY: usize = 6;

/// The pets that were out last time, one name per line.
pub fn saved() -> Vec<String> {
    let text = fs::read_to_string(home().join("current")).unwrap_or_default();
    text.lines().map(str::trim).filter(|n| !n.is_empty()).map(str::to_owned).collect()
}

pub fn save(names: &[String]) {
    // Losing the choice only means the default pet next time.
    let _ = fs::create_dir_all(packs_dir());
    let _ = fs::write(home().join("current"), names.join("\n"));
}

pub fn names() -> Vec<String> {
    let mut packs: Vec<String> = fs::read_dir(packs_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().join("AnimData.xml").is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    packs.sort_by_key(|n| n.to_lowercase());
    packs
}

pub fn load(name: &str, scale: usize) -> Result<Pet, String> {
    if !names().iter().any(|n| n == name) {
        return Err(format!("There is no pet called \"{name}\"."));
    }
    load_pack(&packs_dir().join(name)).map(|p| p.finish(scale)).map_err(|e| format!("{name}: {e}"))
}

pub fn load_dir(dir: &Path, scale: usize) -> Result<Pet, String> {
    load_pack(dir).map(|p| p.finish(scale)).map_err(|e| format!("{}: {e}", dir.display()))
}

/// Facing sideways all the time. Its emotes are an attack, being hit, fainting, another attack and eating.
pub fn load_battle(dir: &Path, scale: usize, right: bool) -> Result<Pet, String> {
    let xml = fs::read_to_string(dir.join("AnimData.xml")).map_err(|e| format!("AnimData.xml: {e}"))?;
    let doc = roxmltree::Document::parse(&xml).map_err(|e| format!("AnimData.xml: {e}"))?;
    let (walk_left, walk_right) = load_walk(dir, &doc)?;
    let side = |names: &[&str]| names.iter().find_map(|name| {
        let mut rows = load_anim(dir, &doc, name).ok()?;
        let row = if rows.len() == 8 { if right { RIGHT } else { LEFT } } else { 0 };
        Some(rows.swap_remove(row))
    });
    let idle = side(&["Idle"]).unwrap_or_else(|| {
        let walk = if right { &walk_right } else { walk_left.as_ref().unwrap_or(&walk_right) };
        Anim { frames: vec![(walk.frames[0].0.clone(), 1000)] }
    });
    let attack = side(&["Attack", "Strike", "Swing", "Shoot", "Charge"]).unwrap_or_else(|| idle.clone());
    let hurt = side(&["Hurt"]).unwrap_or_else(|| idle.clone());
    let mut faint = side(&["Faint", "Sleep"]).unwrap_or_else(|| hurt.clone());
    // It stays down.
    if let Some(last) = faint.frames.last_mut() {
        last.1 = 60_000;
    }
    let other = side(&["SpAttack", "Shoot", "Strike", "Swing", "Charge"]).unwrap_or_else(|| attack.clone());
    let eat = side(&["Eat"]).unwrap_or_else(|| idle.clone());
    let emotes = vec![("Attack", attack), ("Hurt", hurt), ("Faint", faint), ("Shoot", other), ("Eat", eat)];
    Ok(RawPet { walk_left, walk_right, sleep: idle.clone(), idle, emotes, looks: Vec::new() }.finish(scale))
}

/// A tiny synthetic pet for tests that need a Pet without network or disk packs.
#[cfg(test)]
pub fn test_pet() -> Pet {
    let frame = |c: u32| Frame { w: 4, h: 4, px: vec![c; 16] };
    let anim = |c| Anim { frames: vec![(frame(c), 200), (frame(c), 200)] };
    Pet { w: 4, h: 4, scale: 1, anims: [anim(0xff0000ff), anim(0xff00ff00), anim(0xffff0000), anim(0xff808080)], emotes: vec![anim(0xffaabb00)], tricks: vec![("Hop", 400)], looks: Vec::new() }
}

/// Everything a pet can do besides walking, standing and sleeping. `brain.rs` decides when.
/// The second row is what about 200 Pokémon have. Of names that share a sheet, the first one counts.
const EMOTES: &[&str] = &[
    "Attack", "Charge", "Shoot", "Strike", "Swing", "Double", "Rotate", "Hop", "Hurt", "Faint",
    "Eat", "Sit", "LookUp", "Nod", "DeepBreath", "Pose", "Wake", "HitGround", "Cringe",
    "Appeal", "Dance", "Sing", "Shake", "TailWhip", "Emit", "Rumble", "Shock", "Withdraw", "SpAttack",
];

/// These end in a position that it stays in.
const HELD: &[&str] = &["Sit", "LookUp", "Pose"];

/// The moods in which its face is shown.
pub const FACES: &[&str] = &["Normal", "Happy", "Joyous", "Inspired", "Dizzy", "Determined", "Surprised", "Sigh", "Pain"];

pub fn has_face(dir: &Path) -> bool {
    dir.join("faces/Normal.png").is_file()
}

/// Its face, if there is art for it.
pub fn face(dir: &Path, mood: &str) -> Option<Frame> {
    let open = |mood: &str| read_png(&dir.join("faces").join(format!("{mood}.png"))).ok();
    open(mood).or_else(|| open("Normal")).filter(|f| f.w == FACE && f.h == FACE)
}

/// Faces are this many art pixels wide and high.
pub const FACE: usize = 40;

/// The names of all sheets a pet needs, as its `AnimData.xml` says.
pub fn sheets(xml: &str) -> Vec<String> {
    let Ok(doc) = roxmltree::Document::parse(xml) else { return Vec::new() };
    let mut names: Vec<String> = ["Walk", "Idle", "Sleep", "EventSleep"].iter().chain(EMOTES).filter_map(|n| sheet_name(&doc, n)).collect();
    names.sort();
    names.dedup();
    names
}

/// The name of the sheet with this animation, which may be that of another one.
fn sheet_name(doc: &roxmltree::Document, name: &str) -> Option<String> {
    let node = doc.descendants().find(|n| n.has_tag_name("Anim") && text(*n, "Name") == Some(name))?;
    let name = text(node, "CopyOf").unwrap_or(name);
    (!name.contains(['/', '\\', ':'])).then(|| name.to_owned())
}

/// Pictures in the Pokédex are this many art pixels wide and high.
pub const THUMB: usize = 40;

/// The pet standing still, shrunk if needed to fit a Pokédex tile, with the feet at the bottom.
pub fn thumb(dir: &Path) -> Result<Frame, String> {
    let xml = fs::read_to_string(dir.join("AnimData.xml")).map_err(|e| format!("AnimData.xml: {e}"))?;
    let doc = roxmltree::Document::parse(&xml).map_err(|e| format!("AnimData.xml: {e}"))?;
    let rows = load_anim(dir, &doc, "Idle").or_else(|_| load_anim(dir, &doc, "Walk"))?;
    let f = &rows[0].frames[0].0;
    let solid = || f.px.iter().enumerate().filter(|(_, p)| **p != 0).map(|(i, _)| (i % f.w, i / f.w));
    let (Some(left), Some(right)) = (solid().map(|p| p.0).min(), solid().map(|p| p.0).max()) else {
        return Err("the first frame is empty".into());
    };
    let (top, bottom) = (solid().map(|p| p.1).min().unwrap(), solid().map(|p| p.1).max().unwrap());
    let (w, h) = (right - left + 1, bottom - top + 1);
    let full = w.max(h).max(THUMB);
    let (tw, th) = ((w * THUMB / full).max(1), (h * THUMB / full).max(1));
    let mut out = Frame::new(THUMB, THUMB);
    for y in 0..th {
        for x in 0..tw {
            let at = (THUMB - th + y) * THUMB + (THUMB - tw) / 2 + x;
            out.px[at] = f.px[(top + y * h / th) * f.w + left + x * w / tw];
        }
    }
    Ok(out)
}

/// Every Pokémon by Pokédex number, starting at 1, in rows of 32. An empty tile means SpriteCollab
/// has no sprite yet. Made by `make_pictures` below.
pub const PICTURES_ACROSS: usize = 32;
pub fn pictures() -> Frame {
    decode_png(std::io::Cursor::new(include_bytes!("pictures.png"))).expect("built in")
}

fn load_pack(dir: &Path) -> Result<RawPet, String> {
    let xml = fs::read_to_string(dir.join("AnimData.xml")).map_err(|e| format!("AnimData.xml: {e}"))?;
    let doc = roxmltree::Document::parse(&xml).map_err(|e| format!("AnimData.xml: {e}"))?;
    let (walk_left, walk_right) = load_walk(dir, &doc)?;
    let first = |name| load_anim(dir, &doc, name).map(|mut rows| rows.swap_remove(0));
    let mut turned = load_anim(dir, &doc, "Idle").unwrap_or_default();
    let looks = if turned.len() == 8 { [LEFT, LEFT + 1, RIGHT - 1, RIGHT].map(|row| turned[row].clone()).into() } else { Vec::new() };
    let idle = if turned.is_empty() {
        Anim { frames: vec![(walk_right.frames[0].0.clone(), 1000)] }
    } else {
        turned.swap_remove(0)
    };
    // Waking up starts from the way it lies in EventSleep.
    let sleep = first("EventSleep").or_else(|_| first("Sleep")).unwrap_or_else(|_| idle.clone());
    let mut emotes: Vec<(&str, Anim)> = Vec::new();
    let mut seen = Vec::new();
    for name in EMOTES {
        let sheet = sheet_name(&doc, name);
        if !seen.contains(&sheet) && let Ok(mut a) = first(name) {
            if HELD.contains(name) && let Some(last) = a.frames.last_mut() {
                last.1 += 60_000;
            }
            emotes.push((name, a));
            seen.push(sheet);
        }
    }
    Ok(RawPet { walk_left, walk_right, idle, sleep, emotes, looks })
}

/// Eight rows go counter-clockwise from "towards the viewer".
const RIGHT: usize = 2;
const LEFT: usize = 6;

/// To the left, if it has its own art, and to the right.
fn load_walk(dir: &Path, doc: &roxmltree::Document) -> Result<(Option<Anim>, Anim), String> {
    let mut rows = load_anim(dir, doc, "Walk")?;
    Ok(if rows.len() == 8 { (Some(rows.swap_remove(LEFT)), rows.swap_remove(RIGHT)) } else { (None, rows.swap_remove(0)) })
}

/// One `Anim` per facing direction.
fn load_anim(dir: &Path, doc: &roxmltree::Document, name: &str) -> Result<Vec<Anim>, String> {
    let find = |name: &str| {
        doc.descendants()
            .find(|n| n.has_tag_name("Anim") && text(*n, "Name") == Some(name))
            .ok_or(format!("no {name} animation"))
    };
    let mut node = find(name)?;
    if let Some(source) = text(node, "CopyOf") {
        node = find(source)?;
    }
    let sheet_name = text(node, "Name").unwrap_or(name);
    if sheet_name.contains(['/', '\\', ':']) {
        return Err(format!("bad animation name {sheet_name}"));
    }
    let size = |tag| {
        text(node, tag)
            .and_then(|t| t.parse::<usize>().ok())
            .filter(|n| (1..=512).contains(n))
            .ok_or(format!("{name}: bad {tag}"))
    };
    let (w, h) = (size("FrameWidth")?, size("FrameHeight")?);
    let ms: Vec<u32> = node
        .descendants()
        .filter(|n| n.has_tag_name("Duration"))
        .filter_map(|n| n.text()?.trim().parse::<u32>().ok())
        .map(|ticks| ticks.clamp(1, 3600) * 1000 / 60)
        .collect();

    let sheet = read_png(&dir.join(format!("{sheet_name}-Anim.png")))?;
    if ms.is_empty() || sheet.w < w * ms.len() || sheet.h < h {
        return Err(format!("{name}: the sheet is smaller than AnimData.xml says"));
    }
    let cut = |row: usize, col: usize| Frame {
        w,
        h,
        px: (0..h).flat_map(|y| &sheet.px[(row * h + y) * sheet.w + col * w..][..w]).copied().collect(),
    };
    Ok((0..sheet.h / h)
        .map(|row| Anim { frames: ms.iter().enumerate().map(|(col, ms)| (cut(row, col), *ms)).collect() })
        .collect())
}

fn text<'a>(n: roxmltree::Node<'a, '_>, tag: &str) -> Option<&'a str> {
    n.children().find(|c| c.has_tag_name(tag))?.text().map(str::trim)
}

fn read_png(path: &Path) -> Result<Frame, String> {
    let err = |e: &dyn std::fmt::Display| format!("{}: {e}", path.file_name().unwrap_or_default().display());
    decode_png(BufReader::new(fs::File::open(path).map_err(|e| err(&e))?)).map_err(|e| err(&e))
}

fn decode_png(data: impl std::io::BufRead + std::io::Seek) -> Result<Frame, String> {
    let err = |e: &dyn std::fmt::Display| e.to_string();
    let mut dec = png::Decoder::new(data);
    dec.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut r = dec.read_info().map_err(|e| err(&e))?;
    let mut buf = vec![0; r.output_buffer_size().filter(|n| *n <= 64 << 20).ok_or(err(&"too large"))?];
    let info = r.next_frame(&mut buf).map_err(|e| err(&e))?;
    let px = buf[..info.buffer_size()]
        .chunks(info.color_type.samples())
        .map(|p| {
            let (r, g, b, a) = if let [r, g, b, a] = *p { (r, g, b, a) } else { (p[0], p[0], p[0], p[1]) };
            let mul = |c: u8| c as u32 * a as u32 / 255;
            (a as u32) << 24 | mul(r) << 16 | mul(g) << 8 | mul(b)
        })
        .collect();
    Ok(Frame { w: info.width as usize, h: info.height as usize, px })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classic_pikachu_is_complete_and_given_once() {
        let dir = std::env::temp_dir().join(format!("tagalong-classic-{}", std::process::id()));
        assert!(unpack_classic(&dir).unwrap());
        let xml = fs::read_to_string(dir.join("AnimData.xml")).unwrap();
        for sheet in sheets(&xml) {
            let rows = load_anim(&dir, &roxmltree::Document::parse(&xml).unwrap(), &sheet).unwrap();
            assert!(rows[0].frames.iter().all(|(f, _)| f.px.iter().any(|p| *p != 0)), "{sheet}");
        }
        assert!(FACES.iter().all(|mood| dir.join(format!("faces/{mood}.png")).is_file()) && face(&dir, "Normal").is_some());
        assert_eq!(load_dir(&dir, 1).unwrap().looks.len(), 4);
        fs::write(dir.join("xp"), "259").unwrap();
        assert!(!unpack_classic(&dir).unwrap());
        assert_eq!(fs::read_to_string(dir.join("xp")).unwrap(), "259");
        fs::remove_dir_all(dir).unwrap();
    }

    /// Run with a SpriteCollab checkout after it gains new Pokémon:
    /// `SPRITES=<checkout>/sprite cargo test make_pictures -- --ignored --nocapture`
    /// Then reduce it to 256 colours without dithering, which looks the same at half the size.
    #[test]
    #[ignore]
    fn make_pictures() {
        let sprites = PathBuf::from(std::env::var("SPRITES").unwrap());
        let count = crate::pokedex::search("").len();
        let (w, h) = (PICTURES_ACROSS * THUMB, count.div_ceil(PICTURES_ACROSS) * THUMB);
        let mut data = vec![0u8; w * h * 4];
        for id in 1..=count {
            let art = match thumb(&sprites.join(format!("{id:04}"))) {
                Ok(art) => art,
                Err(e) => { println!("{id}: {e}"); continue; }
            };
            for (i, p) in art.px.iter().enumerate().filter(|(_, p)| *p >> 24 >= 128) {
                let x = (id - 1) % PICTURES_ACROSS * THUMB + i % THUMB;
                let y = (id - 1) / PICTURES_ACROSS * THUMB + i / THUMB;
                data[(y * w + x) * 4..][..4].copy_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]);
            }
        }
        let mut enc = png::Encoder::new(fs::File::create("src/pictures.png").unwrap(), w as u32, h as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_compression(png::Compression::High);
        enc.write_header().unwrap().write_image_data(&data).unwrap();
    }

    #[test]
    fn creative_mode_leaves_the_game_alone() {
        let base = std::env::temp_dir().join(format!("tagalong-creative-{}", std::process::id()));
        let mew = base.join("pets/Mew");
        fs::create_dir_all(mew.join("faces")).unwrap();
        fs::write(mew.join("xp"), "777").unwrap();
        fs::write(mew.join("faces/Normal.png"), "x").unwrap();
        fs::write(base.join("current"), "Mew").unwrap();
        let on = base.join("creative/on");

        switch(&base, true, &["Mew".to_owned()]).unwrap();
        assert!(on.is_file() && base.join("creative/pets/Mew/faces/Normal.png").is_file());
        // Its own party is still there the next time.
        fs::write(base.join("creative/current"), "Lugia").unwrap();
        switch(&base, false, &[]).unwrap();
        assert!(!on.is_file());
        switch(&base, true, &["Mew".to_owned()]).unwrap();
        assert_eq!(fs::read_to_string(base.join("creative/current")).unwrap(), "Lugia");

        assert_eq!(fs::read_to_string(base.join("current")).unwrap(), "Mew");
        assert_eq!(fs::read_to_string(mew.join("xp")).unwrap(), "777");
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn pictures_cover_the_whole_pokedex() {
        let (all, count) = (pictures(), crate::pokedex::search("").len());
        assert_eq!((all.w, all.h), (PICTURES_ACROSS * THUMB, count.div_ceil(PICTURES_ACROSS) * THUMB));
        assert!(all.px.iter().all(|p| *p == 0 || p >> 24 == 255));
    }

    /// An 8-direction walk where each row is one flat colour, plus an Idle that copies it.
    fn pack(name: &str, xml: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tagalong-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("AnimData.xml"), xml).unwrap();
        let mut enc = png::Encoder::new(fs::File::create(dir.join("Walk-Anim.png")).unwrap(), 8, 32);
        enc.set_color(png::ColorType::Rgba);
        let data: Vec<u8> = (0..8 * 32).flat_map(|i| [(i / 8 / 4) as u8, 0, 0, 255]).collect();
        enc.write_header().unwrap().write_image_data(&data).unwrap();
        dir
    }

    const XML: &str = "<AnimData><Anims>
        <Anim><Name>Walk</Name><FrameWidth>4</FrameWidth><FrameHeight>4</FrameHeight>
          <Durations><Duration>6</Duration><Duration>12</Duration></Durations></Anim>
        <Anim><Name>Idle</Name><CopyOf>Walk</CopyOf></Anim></Anims></AnimData>";

    #[test]
    fn pack_uses_the_right_rows_and_follows_copies() {
        let dir = pack("ok", XML);
        let raw = load_pack(&dir).unwrap();
        assert_eq!(raw.walk_right.frames[0].0.px[0], 0xff02_0000);
        assert_eq!(raw.walk_left.as_ref().unwrap().frames[0].0.px[0], 0xff06_0000);
        assert_eq!(raw.idle.frames[0].0.px[0], 0xff00_0000);
        assert_eq!(raw.walk_right.at(150), (1, 150));
        let pet = raw.finish(3);
        assert_eq!((pet.w, pet.h), (12, 12));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn broken_packs_are_errors_not_panics() {
        for (i, xml) in [
            "nope",
            "<AnimData/>",
            &XML.replace("<FrameWidth>4", "<FrameWidth>0"),
            &XML.replace("<FrameWidth>4", "<FrameWidth>400"),
            &XML.replace("Duration>", "D>"),
        ]
        .into_iter()
        .enumerate()
        {
            let dir = pack(&format!("bad{i}"), xml);
            assert!(load_pack(&dir).is_err(), "case {i}");
            fs::remove_dir_all(dir).unwrap();
        }
        assert!(load("../..", 1).is_err());
    }

    #[test]
    fn finish_trims_padding_and_puts_feet_on_the_bottom_row() {
        let dir = pack("trim", XML);
        let pet = load_pack(&dir).unwrap().finish(2);
        for a in &pet.anims {
            assert!(a.frames.iter().any(|(f, _)| f.px[(f.h - 1) * f.w..].iter().any(|p| *p != 0)));
            assert!(a.frames.iter().all(|(f, _)| (f.w * 2, f.h * 2) == (pet.w, pet.h)));
            let big = a.frames[0].0.enlarged(2);
            assert_eq!((big.w, big.h, big.px.len()), (pet.w, pet.h, pet.w * pet.h));
            assert!(big.px.iter().enumerate().all(|(i, p)| *p == a.frames[0].0.px[i / big.w / 2 * pet.w / 2 + i % big.w / 2]));
            // Both frames look the same, so they become one: 6 + 12 ticks.
            assert_eq!((a.frames.len(), a.frames[0].1), (1, 300));
        }
        fs::remove_dir_all(dir).unwrap();
    }
}

//! Downloads Pokémon sprites from SpriteCollab into ~/.tagalong/pets/.

use crate::{pokedex, sprite, state};
use net::Session;
use std::{fs, path::Path, sync::Mutex};

const BASE: &str = "https://raw.githubusercontent.com/PMDCollab/SpriteCollab/master";

/// Marks a folder that has everything there is for it.
const COMPLETE: &str = "complete";
/// Files downloaded at the same time.
const AT_ONCE: usize = 6;

/// One fetch in this many is shiny.
const SHINY_ODDS: u32 = 20;

/// `shiny` is `None` to leave it to luck. A Pokémon without shiny art comes in its normal colours.
pub fn fetch(query: &str, shiny: Option<bool>) -> Result<String, String> {
    let (id, name) = pokedex::lookup(query)
        .ok_or_else(|| format!("No Pokémon matches \"{query}\". Try a name or Pokédex number."))?;
    let dir = sprite::packs_dir().join(&name);
    let installed = dir.join("AnimData.xml").is_file();
    if installed && (shiny != Some(true) || state::is_shiny(&name)) {
        return Err(format!("{name} is already installed. Delete the folder to re-fetch."));
    }

    let (files, is_shiny) = art(id, shiny)?;
    if installed && !is_shiny {
        return Err(format!("There is no shiny {name}."));
    }
    install(&dir, &files, is_shiny).map_err(|e| format!("Could not save {name}: {e}"))?;
    Ok(name)
}

/// Any file, for the updates.
#[cfg(windows)]
pub fn get(url: &str) -> Result<Vec<u8>, String> {
    Session::open()?.download(url)
}

/// The sheets, and whether they are shiny.
fn art(id: u32, shiny: Option<bool>) -> Result<(Files, bool), String> {
    let lucky = || std::time::UNIX_EPOCH.elapsed().is_ok_and(|d| d.subsec_micros() % SHINY_ODDS == 0);
    if shiny.unwrap_or_else(lucky)
        && let Ok(files) = download(&format!("{id:04}/0000/0001"))
    {
        return Ok((files, true));
    }
    Ok((download(&format!("{id:04}"))?, false))
}

/// Get a Pokémon ready to turn up in the wild. Returns its name.
pub fn fetch_wild(name: &str) -> Result<String, String> {
    let (id, name) = pokedex::lookup(name).ok_or("No such Pokémon.")?;
    let (files, shiny) = art(id, None)?;
    install(&sprite::wild_dir(), &files, shiny).map_err(|e| format!("Could not save {name}: {e}"))?;
    Ok(name)
}

/// Returns the name of the Mega form.
pub fn fetch_mega(name: &str) -> Result<String, String> {
    let (Some((id, _)), Some(mega)) = (pokedex::lookup(name), state::mega(name)) else {
        return Err(format!("{name} has no Mega form."));
    };
    let shiny = mega.shiny && state::is_shiny(name);
    let files = download(&form_path(id, mega.form, shiny))?;
    install(&sprite::mega_dir(name), &files, shiny).map_err(|e| format!("Could not save {}: {e}", mega.title))?;
    Ok(mega.title.to_owned())
}

fn form_path(id: u32, form: u32, shiny: bool) -> String {
    format!("{id:04}/{form:04}{}", if shiny { "/0001" } else { "" })
}

/// Pets from before v0.10 have fewer animations and no faces. Get what is missing, without touching what is there.
pub fn complete(name: &str) -> Result<String, String> {
    let (id, _) = pokedex::lookup(name).ok_or("No such Pokémon.")?;
    let dir = sprite::packs_dir().join(name);
    let mut forms = vec![(dir, if state::is_shiny(name) { form_path(id, 0, true) } else { format!("{id:04}") })];
    if let Some(mega) = state::mega(name) {
        let dir = sprite::mega_dir(name);
        let shiny = dir.join("shiny").is_file();
        forms.push((dir, form_path(id, mega.form, shiny)));
    }
    for (dir, path) in forms {
        let Ok(xml) = fs::read_to_string(dir.join("AnimData.xml")) else { continue };
        if is_complete(&dir) {
            continue;
        }
        let missing = wanted(&xml, &path).into_iter().filter(|(file, _)| !dir.join(file).is_file()).collect();
        let (files, all) = get_all(missing);
        let saved = write(&dir, &files).is_ok();
        if !saved || !all {
            return Err(format!("Some of the art for {name} could not be downloaded."));
        }
        let _ = fs::write(dir.join(COMPLETE), "");
    }
    Ok(name.to_owned())
}

pub fn is_complete(dir: &Path) -> bool {
    dir.join(COMPLETE).is_file()
}

type Files = Vec<(String, Vec<u8>)>;

/// Everything goes to memory first, so a dropped connection never leaves half a Pokémon behind.
/// `path` is that of the form, such as "0025/0000/0001".
fn download(path: &str) -> Result<Files, String> {
    let xml = Session::open()?.download(&format!("{BASE}/sprite/{path}/AnimData.xml"))?;
    let (mut files, all) = get_all(wanted(&String::from_utf8_lossy(&xml), path));
    if !files.iter().any(|f| f.0 == "Walk-Anim.png") {
        return Err(format!("Download failed: {BASE}/sprite/{path}/Walk-Anim.png"));
    }
    if all {
        files.push((COMPLETE.to_owned(), Vec::new()));
    }
    // Last, because a folder counts as installed once this file is there.
    files.push(("AnimData.xml".to_owned(), xml));
    Ok(files)
}

/// The sheets and faces of a form, and where to get them.
fn wanted(xml: &str, path: &str) -> Vec<(String, String)> {
    let sheets = sprite::sheets(xml).into_iter().map(|s| format!("{s}-Anim.png")).map(|f| (f.clone(), format!("{BASE}/sprite/{path}/{f}")));
    let faces = sprite::FACES.iter().map(|mood| (format!("faces/{mood}.png"), format!("{BASE}/portrait/{path}/{mood}.png")));
    sheets.chain(faces).collect()
}

/// Whatever could be downloaded, and whether that is all that exists.
fn get_all(list: Vec<(String, String)>) -> (Files, bool) {
    let (todo, done) = (Mutex::new(list), Mutex::new((Files::new(), true)));
    std::thread::scope(|s| {
        for _ in 0..AT_ONCE {
            s.spawn(|| {
                let session = Session::open();
                loop {
                    let Some((file, url)) = todo.lock().unwrap().pop() else { break };
                    let result = session.as_ref().map_err(String::clone).and_then(|s| s.download(&url));
                    let mut done = done.lock().unwrap();
                    match result {
                        Ok(data) => done.0.push((file, data)),
                        // Not every Pokémon has every face.
                        Err(e) => done.1 &= e.contains("HTTP 404") || e.contains("error: 404"),
                    }
                }
            });
        }
    });
    done.into_inner().unwrap()
}

fn write(dir: &Path, files: &Files) -> std::io::Result<()> {
    files.iter().try_for_each(|(name, data)| {
        let path = dir.join(name);
        fs::create_dir_all(path.parent().unwrap_or(dir))?;
        fs::write(path, data)
    })
}

fn install(dir: &Path, files: &Files, shiny: bool) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    // A shiny can replace the normal colours: drop old sheets, keep the XP.
    for old in fs::read_dir(dir)?.flatten() {
        let name = old.file_name();
        if name == "AnimData.xml" || name == "shiny" || name == COMPLETE || name.to_string_lossy().ends_with("-Anim.png") {
            fs::remove_file(old.path())?;
        }
    }
    if shiny {
        fs::write(dir.join("shiny"), "")?;
    }
    if dir.join("faces").is_dir() {
        fs::remove_dir_all(dir.join("faces"))?;
    }
    write(dir, files)
}

#[cfg(windows)]
mod net {
    use std::ptr::{null, null_mut};

    #[link(name = "wininet")]
    unsafe extern "system" {
        fn InternetOpenW(a: *const u16, t: u32, p: *const u16, b: *const u16, f: u32) -> *mut u8;
        fn InternetOpenUrlW(s: *mut u8, u: *const u16, h: *const u16, hl: u32, f: u32, c: usize) -> *mut u8;
        fn InternetReadFile(h: *mut u8, buf: *mut u8, sz: u32, rd: *mut u32) -> i32;
        fn InternetCloseHandle(h: *mut u8) -> i32;
        fn HttpQueryInfoW(h: *mut u8, info: u32, buf: *mut u8, len: *mut u32, idx: *mut u32) -> i32;
    }

    pub struct Session(*mut u8);

    impl Session {
        pub fn open() -> Result<Self, String> {
            let agent: Vec<u16> = "tagalong/0.2".encode_utf16().chain([0]).collect();
            let h = unsafe { InternetOpenW(agent.as_ptr(), 0, null(), null(), 0) };
            if h.is_null() { return Err("Could not open internet session".into()); }
            Ok(Self(h))
        }

        pub fn download(&self, url: &str) -> Result<Vec<u8>, String> {
            let url_w: Vec<u16> = url.encode_utf16().chain([0]).collect();
            unsafe {
                // INTERNET_FLAG_RELOAD | INTERNET_FLAG_SECURE | INTERNET_FLAG_NO_CACHE_WRITE
                let handle = InternetOpenUrlW(self.0, url_w.as_ptr(), null(), 0, 0x84800000, 0);
                if handle.is_null() {
                    return Err(format!("Download failed: {url}"));
                }
                let mut status = 0u32;
                let mut slen = 4u32;
                HttpQueryInfoW(handle, 19 | 0x20000000, &mut status as *mut u32 as _, &mut slen, null_mut());
                if status >= 400 {
                    InternetCloseHandle(handle);
                    return Err(format!("HTTP {status}: {url}"));
                }
                let mut data = Vec::new();
                let mut buf = [0u8; 8192];
                let complete = loop {
                    let mut n = 0u32;
                    if InternetReadFile(handle, buf.as_mut_ptr(), buf.len() as u32, &mut n) == 0 { break false; }
                    if n == 0 { break true; }
                    data.extend_from_slice(&buf[..n as usize]);
                };
                InternetCloseHandle(handle);
                if !complete || data.is_empty() {
                    return Err(format!("Download was cut off: {url}"));
                }
                Ok(data)
            }
        }
    }

    impl Drop for Session {
        fn drop(&mut self) {
            unsafe { InternetCloseHandle(self.0); }
        }
    }
}

#[cfg(not(windows))]
mod net {
    use std::process::Command;

    pub struct Session;

    impl Session {
        pub fn open() -> Result<Self, String> { Ok(Self) }

        pub fn download(&self, url: &str) -> Result<Vec<u8>, String> {
            let out = Command::new("curl")
                .args(["-fsSL", "--max-time", "30"])
                .arg(url).output()
                .map_err(|e| format!("curl is needed to download sprites: {e}"))?;
            if !out.status.success() {
                let msg = String::from_utf8_lossy(&out.stderr);
                return Err(format!("Download failed: {url}\n  {}", msg.trim()));
            }
            Ok(out.stdout)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installing_a_shiny_replaces_sheets_but_keeps_xp() {
        let dir = std::env::temp_dir().join(format!("tagalong-install-{}", std::process::id()));
        let files = |names: &[&str]| names.iter().map(|n| (n.to_string(), b"x".to_vec())).collect::<Files>();
        install(&dir, &files(&["Walk-Anim.png", "Hop-Anim.png", "AnimData.xml"]), false).unwrap();
        fs::write(dir.join("xp"), "259").unwrap();
        install(&dir, &files(&["Walk-Anim.png", "AnimData.xml"]), true).unwrap();
        assert!(dir.join("shiny").is_file() && dir.join("Walk-Anim.png").is_file());
        assert!(!dir.join("Hop-Anim.png").exists());
        assert_eq!(fs::read_to_string(dir.join("xp")).unwrap(), "259");
        fs::remove_dir_all(dir).unwrap();
    }
}

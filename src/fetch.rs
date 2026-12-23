//! Downloads Pokémon sprites from SpriteCollab into ~/.tagalong/pets/.

use crate::{pokedex, sprite};
use std::fs;

const BASE: &str = "https://raw.githubusercontent.com/PMDCollab/SpriteCollab/master/sprite";

pub fn fetch(query: &str) -> Result<String, String> {
    let (id, name) = pokedex::lookup(query)
        .ok_or_else(|| format!("No Pokémon matches \"{query}\". Try a name or Pokédex number."))?;
    let dir = sprite::packs_dir().join(&name);
    if dir.join("AnimData.xml").is_file() {
        return Err(format!("{name} is already installed. Delete the folder to re-fetch."));
    }
    fs::create_dir_all(&dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;

    let base = format!("{BASE}/{id:04}");
    let session = Session::open()?;

    for file in ["AnimData.xml", "Walk-Anim.png"] {
        session.download(&format!("{base}/{file}"), &dir.join(file))
            .map_err(|e| { let _ = fs::remove_dir_all(&dir); e })?;
    }
    for file in ["Idle-Anim.png", "Sleep-Anim.png", "Attack-Anim.png", "Charge-Anim.png",
                  "Shoot-Anim.png", "Strike-Anim.png", "Swing-Anim.png", "Double-Anim.png",
                  "Rotate-Anim.png", "Hop-Anim.png", "Hurt-Anim.png", "Faint-Anim.png"] {
        let _ = session.download(&format!("{base}/{file}"), &dir.join(file));
    }

    sprite::save(&name);
    Ok(name)
}

#[cfg(windows)]
mod net {
    use std::{fs, path::Path, ptr::{null, null_mut}};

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

        pub fn download(&self, url: &str, dest: &Path) -> Result<(), String> {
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
                loop {
                    let mut n = 0u32;
                    if InternetReadFile(handle, buf.as_mut_ptr(), buf.len() as u32, &mut n) == 0 || n == 0 {
                        break;
                    }
                    data.extend_from_slice(&buf[..n as usize]);
                }
                InternetCloseHandle(handle);
                if data.is_empty() {
                    return Err(format!("Empty response: {url}"));
                }
                fs::write(dest, &data).map_err(|e| format!("Write failed: {e}"))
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
    use std::{fs, path::Path, process::Command};

    pub struct Session;

    impl Session {
        pub fn open() -> Result<Self, String> { Ok(Self) }

        pub fn download(&self, url: &str, dest: &Path) -> Result<(), String> {
            let out = Command::new("curl")
                .args(["-fsSL", "--max-time", "30", "-o"])
                .arg(dest).arg(url).output()
                .map_err(|e| format!("curl is needed to download sprites: {e}"))?;
            if !out.status.success() {
                let _ = fs::remove_file(dest);
                let msg = String::from_utf8_lossy(&out.stderr);
                return Err(format!("Download failed: {url}\n  {}", msg.trim()));
            }
            Ok(())
        }
    }
}

use net::Session;

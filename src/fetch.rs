//! Downloads Pokémon sprites from SpriteCollab into ~/.tagalong/pets/.

use crate::{pokedex, sprite};
use std::{fs, path::Path};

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

    for file in ["AnimData.xml", "Walk-Anim.png"] {
        download(&format!("{base}/{file}"), &dir.join(file))
            .map_err(|e| { let _ = fs::remove_dir_all(&dir); e })?;
    }
    for file in ["Idle-Anim.png", "Sleep-Anim.png"] {
        let _ = download(&format!("{base}/{file}"), &dir.join(file));
    }

    sprite::save(&name);
    Ok(name)
}

#[cfg(windows)]
fn download(url: &str, dest: &Path) -> Result<(), String> {
    #[link(name = "urlmon")]
    unsafe extern "system" {
        fn URLDownloadToFileW(
            caller: *mut u8, url: *const u16, file: *const u16, reserved: u32, cb: *mut u8,
        ) -> i32;
    }
    let url_w: Vec<u16> = url.encode_utf16().chain([0]).collect();
    let path_w: Vec<u16> = dest.to_string_lossy().encode_utf16().chain([0]).collect();
    let hr = unsafe {
        URLDownloadToFileW(std::ptr::null_mut(), url_w.as_ptr(), path_w.as_ptr(), 0, std::ptr::null_mut())
    };
    if hr == 0 { Ok(()) } else {
        let _ = fs::remove_file(dest);
        Err(format!("Download failed: {url} (0x{hr:08X})"))
    }
}

#[cfg(not(windows))]
fn download(url: &str, dest: &Path) -> Result<(), String> {
    use std::process::Command;
    let out = Command::new("curl")
        .args(["-fsSL", "--max-time", "30", "-o"])
        .arg(dest)
        .arg(url)
        .output()
        .map_err(|e| format!("curl is needed to download sprites: {e}"))?;
    if !out.status.success() {
        let _ = fs::remove_file(dest);
        let msg = String::from_utf8_lossy(&out.stderr);
        return Err(format!("Download failed: {url}\n  {}", msg.trim()));
    }
    Ok(())
}

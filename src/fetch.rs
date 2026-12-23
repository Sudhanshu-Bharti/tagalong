//! Downloads Pokémon sprites from SpriteCollab into ~/.tagalong/pets/.

use crate::{pokedex, sprite};
use std::{fs, path::Path, process::Command};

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
    println!("Downloading {name} (#{id})...");

    // Required files.
    for file in ["AnimData.xml", "Walk-Anim.png"] {
        download(&format!("{base}/{file}"), &dir.join(file))
            .map_err(|e| { let _ = fs::remove_dir_all(&dir); e })?;
        println!("  {file}");
    }
    // Optional animations.
    for file in ["Idle-Anim.png", "Sleep-Anim.png"] {
        if download(&format!("{base}/{file}"), &dir.join(file)).is_ok() {
            println!("  {file}");
        }
    }

    sprite::save(&name);
    Ok(name)
}

fn download(url: &str, dest: &Path) -> Result<(), String> {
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

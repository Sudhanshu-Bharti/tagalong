//! Newer versions, from the releases on GitHub.

use crate::{fetch, sprite};
use std::{fs, path::{Path, PathBuf}};

const REPO: &str = "Sudhanshu-Bharti/tagalong";
/// The file with the version that did not start.
const SKIP: &str = "bad-update";

#[derive(Clone, PartialEq, Debug)]
pub struct Update {
    /// As in "v1.2.3".
    pub tag: String,
    size: usize,
}

/// The latest release, if it is newer than this program.
pub fn check() -> Result<Option<Update>, String> {
    let reply = fetch::get(&format!("https://api.github.com/repos/{REPO}/releases/latest"))?;
    Ok(newer(&String::from_utf8_lossy(&reply), env!("CARGO_PKG_VERSION")))
}

/// What GitHub's `reply` offers, if that is newer than `current`.
fn newer(reply: &str, current: &str) -> Option<Update> {
    // Quotes inside the release notes are escaped, so these can only be the real keys.
    let value = |key: &str| {
        let rest = reply.split_once(&format!("\"{key}\":"))?.1.trim_start().trim_start_matches('"');
        rest.split(['"', ',', '}']).next()
    };
    let tag = value("tag_name")?;
    let size = value("size")?.trim().parse().ok()?;
    (version(tag.strip_prefix('v')?)? > version(current)?).then(|| Update { tag: tag.to_owned(), size })
}

fn version(text: &str) -> Option<[u32; 3]> {
    let parts: Option<Vec<u32>> = text.split('.').map(|n| n.parse().ok()).collect();
    parts?.try_into().ok()
}

/// Put the new version in place of `exe`, which may be running.
pub fn install(update: &Update, exe: &Path) -> Result<(), String> {
    let data = fetch::get(&format!("https://github.com/{REPO}/releases/download/{}/tagalong.exe", update.tag))?;
    if data.len() != update.size || !data.starts_with(b"MZ") {
        return Err("The download is damaged.".into());
    }
    replace(exe, &data).map_err(|e| format!("{} could not be replaced: {e}", exe.display()))
}

/// Windows lets a running program be renamed, but not overwritten.
fn replace(exe: &Path, data: &[u8]) -> std::io::Result<()> {
    let (new, old) = (exe.with_extension("new"), old(exe));
    fs::write(&new, data)?;
    if old.exists() {
        fs::remove_file(&old)?;
    }
    fs::rename(exe, &old)?;
    fs::rename(&new, exe).inspect_err(|_| { let _ = fs::rename(&old, exe); })
}

/// Go back to the version before the update.
pub fn undo(exe: &Path) -> std::io::Result<()> {
    fs::rename(old(exe), exe)
}

/// Do not install this version by itself again.
pub fn mark_bad(update: &Update) {
    sprite::write(SKIP, &update.tag);
}

pub fn is_bad(update: &Update) -> bool {
    sprite::read(SKIP) == update.tag
}

/// Where the version before an update is, until `clean_up`.
fn old(exe: &Path) -> PathBuf {
    exe.with_extension("old")
}

pub fn clean_up(exe: &Path) {
    let _ = fs::remove_file(old(exe));
}

pub fn report_url() -> String {
    format!("https://github.com/{REPO}/issues/new?template=problem.yml&version={}", env!("CARGO_PKG_VERSION"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_newer_release_is_offered() {
        let reply = r#"{"tag_name": "v0.10.0","name":"x","assets":[{"size":  123,"id":4}],"body":"the \"tag_name\": \"v9.9.9\""}"#;
        assert_eq!(newer(reply, "0.9.1"), Some(Update { tag: "v0.10.0".into(), size: 123 }));
        assert_eq!((newer(reply, "0.10.0"), newer(reply, "1.0.0")), (None, None));
        assert_eq!(newer(r#"{"tag_name":"v2.0.0-beta","size":1}"#, "0.1.0"), None);
        assert_eq!(newer(r#"{"message":"API rate limit exceeded"}"#, "0.1.0"), None);
    }

    #[test]
    fn replacing_keeps_the_old_one_until_cleaned_up() {
        let dir = std::env::temp_dir().join(format!("tagalong-update-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("tagalong.exe");
        fs::write(&exe, "one").unwrap();
        // Twice, as if the first update had not been cleaned up.
        replace(&exe, b"two").unwrap();
        replace(&exe, b"three").unwrap();
        assert_eq!((fs::read(&exe).unwrap(), fs::read(old(&exe)).unwrap()), (b"three".to_vec(), b"two".to_vec()));
        undo(&exe).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"two");
        replace(&exe, b"four").unwrap();
        clean_up(&exe);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(dir).unwrap();
    }
}

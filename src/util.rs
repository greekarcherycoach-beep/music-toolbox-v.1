//! Κοινά βοηθητικά: κανονικοποίηση ονομάτων, μετακίνηση αρχείων, αρχείο αναιρέσεων (journal).
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

pub const AUDIO_EXT: &[&str] = &["flac", "mp3", "m4a", "mp4", "ogg", "opus", "wav", "wma", "aac", "ape", "wv", "aiff", "aif"];
pub const LOSSLESS_EXT: &[&str] = &["flac", "wav", "ape", "wv", "aiff", "aif"];
pub const SKIP_DIRS: &[&str] = &["_Duplicates", "_Originals"];
pub const COMPANION_EXT: &[&str] = &["jpg", "jpeg", "png", "lrc"];

pub fn ext_of(p: &Path) -> String {
    p.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase()
}

pub fn is_audio(p: &Path) -> bool {
    AUDIO_EXT.contains(&ext_of(p).as_str())
}

pub fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Μικρά γράμματα, μόνο γράμματα/ψηφία (όπως το `norm` του αρχικού script).
pub fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

pub fn similar(a: &str, b: &str) -> f64 {
    let (a, b) = (norm(a), norm(b));
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    strsim::normalized_levenshtein(&a, &b)
}

pub fn first_int(s: &str) -> Option<u32> {
    let t = s.trim_start();
    let digits: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

static WS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());

/// Κάνει ένα όνομα ασφαλές για αρχείο/φάκελο σε Windows, macOS και Linux.
pub fn sanitize(name: &str) -> String {
    let s = name.replace(':', " -").replace('"', "'");
    let s: String = s.chars().map(|c| if "<>/\\|?*".contains(c) || (c as u32) < 32 { '_' } else { c }).collect();
    let s = WS.replace_all(&s, " ");
    s.trim().trim_end_matches(['.', ' ']).to_string()
}

pub fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

pub fn unique_path(path: &Path) -> PathBuf {
    if !path.exists() {
        return path.to_path_buf();
    }
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let dir = path.parent().unwrap_or(Path::new("."));
    (2..).map(|n| dir.join(format!("{stem} ({n}){ext}"))).find(|p| !p.exists()).unwrap()
}

/// Μετακίνηση/μετονομασία· δουλεύει με αλλαγή μόνο κεφαλαίων και ανάμεσα σε δίσκους.
pub fn move_file(src: &Path, dst: &Path) -> std::io::Result<()> {
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if same_path(src, dst) && src != dst {
        let mut tmp = src.as_os_str().to_owned();
        tmp.push(".tmp_rename");
        let tmp = PathBuf::from(tmp);
        std::fs::rename(src, &tmp)?;
        return std::fs::rename(&tmp, dst);
    }
    if std::fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    std::fs::copy(src, dst)?;
    std::fs::remove_file(src)
}

/// Διαγράφει άδειους υποφακέλους (όχι τη ρίζα). Επιστρέφει πόσους.
pub fn prune_empty_dirs(root: &Path) -> usize {
    let mut removed = 0;
    for entry in walkdir::WalkDir::new(root).contents_first(true).into_iter().flatten() {
        if entry.file_type().is_dir() && entry.path() != root && std::fs::remove_dir(entry.path()).is_ok() {
            removed += 1;
        }
    }
    removed
}

// ------------------------------------------------------------------ αρχείο αναιρέσεων
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct MoveEntry {
    pub old: String,
    pub new: String,
}

#[derive(Serialize, Deserialize)]
struct Batch {
    time: u64,
    entries: Vec<serde_json::Value>,
}

pub fn journal_dir() -> PathBuf {
    if let Ok(p) = std::env::var("MUSIC_TOOLBOX_DATA") {
        return PathBuf::from(p);
    }
    dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("MusicToolbox").join("journal")
}

fn journal_file(kind: &str) -> PathBuf {
    journal_dir().join(format!("{kind}.json"))
}

pub fn journal_add<T: Serialize>(kind: &str, entries: &[T]) {
    if entries.is_empty() {
        return;
    }
    let _ = std::fs::create_dir_all(journal_dir());
    let p = journal_file(kind);
    let mut data: Vec<Batch> = std::fs::read_to_string(&p).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    data.push(Batch { time, entries: entries.iter().filter_map(|e| serde_json::to_value(e).ok()).collect() });
    if data.len() > 20 {
        data.remove(0);
    }
    if let Ok(s) = serde_json::to_string_pretty(&data) {
        let _ = std::fs::write(p, s);
    }
}

pub fn journal_pop<T: DeserializeOwned>(kind: &str) -> Option<Vec<T>> {
    let p = journal_file(kind);
    let mut data: Vec<Batch> = serde_json::from_str(&std::fs::read_to_string(&p).ok()?).ok()?;
    let last = data.pop()?;
    let _ = std::fs::write(p, serde_json::to_string_pretty(&data).ok()?);
    Some(last.entries.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect())
}

/// Αναιρεί την τελευταία ομαδική μετακίνηση. Επιστρέφει (επιτυχίες, αποτυχίες).
pub fn undo_moves(kind: &str) -> Option<(usize, usize)> {
    let entries: Vec<MoveEntry> = journal_pop(kind)?;
    let (mut ok, mut bad) = (0, 0);
    for e in entries.iter().rev() {
        let (old, new) = (PathBuf::from(&e.old), PathBuf::from(&e.new));
        if new.exists() && !old.exists() && move_file(&new, &old).is_ok() {
            ok += 1;
        } else {
            bad += 1;
        }
    }
    Some((ok, bad))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_and_norm() {
        assert_eq!(sanitize("AC/DC: Back In Black?"), "AC_DC - Back In Black_");
        assert_eq!(norm("Hip-Hop & Rap!"), "hiphoprap");
        assert_eq!(norm("Ελληνικά Τραγούδια"), "ελληνικάτραγούδια");
        assert_eq!(first_int("07/12"), Some(7));
        assert!(similar("Song One", "song  one!") > 0.99);
    }
}

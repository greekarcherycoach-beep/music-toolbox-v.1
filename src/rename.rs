//! Μετονομασία αρχείων, συμπλήρωση tags από το όνομα και οργάνωση σε φακέλους.
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use crate::jobs::Ctx;
use crate::tags::{write_changes, TagChanges, Track};
use crate::util::*;

pub const PRESETS: &[&str] = &[
    "{track} - {title}",
    "{artist} - {title}",
    "{track} - {artist} - {title}",
    "{artist} - {album} - {track} - {title}",
    "{album} - {track} - {title}",
    "{albumartist} - {album} - {track} {title}",
];

#[derive(Clone, Debug, Default)]
pub struct Info {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub albumartist: String,
    pub track: String,
    pub disc: String,
    pub year: String,
    /// Πεδία που συμπληρώθηκαν από το όνομα αρχείου (όχι από tags).
    pub from_filename: Vec<&'static str>,
    pub online: bool,
}

static TRACK_PREFIX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d{1,3})\s*[\.\-_\s]\s*(.+)$").unwrap());
static ONLY_NUM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d{1,3}$").unwrap());
static MULTI_DASH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\s*-\s*){2,}").unwrap());
static EDGE_DASH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*-\s*|\s*-\s*$").unwrap());
static TOKEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{(\w+)\}").unwrap());

/// Μαντεύει στοιχεία από ονόματα τύπου «Artist - Album - 05 Title».
pub fn parse_filename(path: &Path) -> Info {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut info = Info::default();
    let mut parts: Vec<String> = stem.split(" - ").map(|p| p.trim().to_string()).collect();
    let last = parts.pop().unwrap_or_default();
    if let Some(c) = TRACK_PREFIX.captures(&last) {
        info.track = c[1].to_string();
        info.title = c[2].trim().to_string();
    } else {
        info.title = last;
    }
    if let Some(l) = parts.last() {
        if ONLY_NUM.is_match(l) && info.track.is_empty() {
            info.track = parts.pop().unwrap();
        }
    }
    match parts.len() {
        0 => {}
        1 => info.artist = parts[0].clone(),
        _ => {
            info.artist = parts[0].clone();
            info.album = parts[1].clone();
        }
    }
    info
}

/// Tags πρώτα, όνομα αρχείου για ό,τι λείπει.
pub fn info_for(t: &Track) -> Info {
    let g = parse_filename(&t.path);
    let mut i = Info {
        title: t.title.clone(),
        artist: t.artist.clone(),
        album: t.album.clone(),
        albumartist: t.albumartist.clone(),
        track: t.track.clone(),
        disc: t.disc.clone(),
        year: t.year.clone(),
        ..Default::default()
    };
    macro_rules! fill {
        ($f:ident, $n:expr) => {
            if i.$f.is_empty() && !g.$f.is_empty() {
                i.$f = g.$f.clone();
                i.from_filename.push($n);
            }
        };
    }
    fill!(title, "title");
    fill!(artist, "artist");
    fill!(album, "album");
    fill!(track, "track");
    if i.albumartist.is_empty() {
        i.albumartist = i.artist.clone();
    }
    i
}

pub fn build_name(pattern: &str, i: &Info) -> String {
    let track = first_int(&i.track).map(|n| format!("{n:02}")).unwrap_or_default();
    let disc = first_int(&i.disc).map(|n| n.to_string()).unwrap_or_default();
    let r = TOKEN.replace_all(pattern, |c: &regex::Captures| match &c[1] {
        "title" => i.title.clone(),
        "artist" => i.artist.clone(),
        "album" => i.album.clone(),
        "albumartist" => i.albumartist.clone(),
        "track" => track.clone(),
        "disc" => disc.clone(),
        "year" => i.year.clone(),
        _ => String::new(),
    });
    let r = MULTI_DASH.replace_all(&r, " - ");
    let r = EDGE_DASH.replace_all(&r, "");
    sanitize(&r)
}

fn folder_parts(i: &Info, folder_pattern: &str) -> Vec<String> {
    folder_pattern
        .replace('\\', "/")
        .split('/')
        .filter(|p| !p.trim().is_empty())
        .map(|p| {
            let s = build_name(p, i);
            if !s.is_empty() {
                s
            } else if p.contains("{album}") {
                "Singles".into()
            } else if p.contains("artist") {
                "Unknown Artist".into()
            } else {
                "Unknown".into()
            }
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Ready,
    Same,
    Conflict,
    Exists,
    Empty,
}

#[derive(Clone, Debug)]
pub struct RenameRow {
    pub path: PathBuf,
    pub new_path: PathBuf,
    pub status: Status,
    pub checked: bool,
    pub info: Info,
}

pub fn plan_rename(
    tracks: &[Track],
    pattern: &str,
    root: &Path,
    organize: bool,
    folder_pattern: &str,
    online: &HashMap<PathBuf, Info>,
) -> Vec<RenameRow> {
    let mut rows: Vec<RenameRow> = tracks
        .iter()
        .map(|t| {
            let info = online.get(&t.path).cloned().unwrap_or_else(|| info_for(t));
            let nm = build_name(pattern, &info);
            if nm.is_empty() {
                return RenameRow { path: t.path.clone(), new_path: PathBuf::new(), status: Status::Empty, checked: false, info };
            }
            let base =
                if organize { folder_parts(&info, folder_pattern).iter().fold(root.to_path_buf(), |p, s| p.join(s)) } else { t.dir() };
            let new_path = base.join(format!("{nm}.{}", t.ext));
            RenameRow { path: t.path.clone(), new_path, status: Status::Ready, checked: true, info }
        })
        .collect();
    let mut count: HashMap<String, usize> = HashMap::new();
    for r in rows.iter().filter(|r| r.status != Status::Empty) {
        *count.entry(r.new_path.to_string_lossy().to_lowercase()).or_default() += 1;
    }
    for r in rows.iter_mut().filter(|r| r.status != Status::Empty) {
        if r.path == r.new_path {
            r.status = Status::Same;
            r.checked = false;
        } else if count[&r.new_path.to_string_lossy().to_lowercase()] > 1 {
            r.status = Status::Conflict;
            r.checked = false;
        } else if r.new_path.exists() && !same_path(&r.path, &r.new_path) {
            r.status = Status::Exists;
            r.checked = false;
        }
    }
    rows
}

fn changes_from(i: &Info, keys: &[&str]) -> TagChanges {
    let mut c = TagChanges::default();
    for k in keys {
        match *k {
            "title" if !i.title.is_empty() => c.title = Some(i.title.clone()),
            "artist" if !i.artist.is_empty() => c.artist = Some(i.artist.clone()),
            "album" if !i.album.is_empty() => c.album = Some(i.album.clone()),
            "albumartist" if !i.albumartist.is_empty() => c.albumartist = Some(i.albumartist.clone()),
            "track" if !i.track.is_empty() => c.track = Some(i.track.clone()),
            "disc" if !i.disc.is_empty() => c.disc = Some(i.disc.clone()),
            "year" if !i.year.is_empty() => c.year = Some(i.year.clone()),
            _ => {}
        }
    }
    c
}

/// Εφαρμόζει τις επιλεγμένες γραμμές. Επιστρέφει (επιτυχίες, σφάλματα).
pub fn apply_rename(rows: &[RenameRow], root: &Path, fill_missing: bool, write_online: bool, ctx: &Ctx) -> (usize, usize) {
    let todo: Vec<&RenameRow> = rows.iter().filter(|r| r.checked && r.status == Status::Ready).collect();
    let (mut ok, mut bad) = (0, 0);
    let mut journal: Vec<MoveEntry> = Vec::new();
    let mut dirs: HashMap<PathBuf, HashSet<PathBuf>> = HashMap::new();
    for (n, r) in todo.iter().enumerate() {
        if ctx.cancelled() {
            break;
        }
        let ch = if r.info.online && write_online {
            changes_from(&r.info, &["title", "artist", "album", "albumartist", "track", "disc", "year"])
        } else if fill_missing && !r.info.from_filename.is_empty() {
            changes_from(&r.info, &r.info.from_filename)
        } else {
            TagChanges::default()
        };
        if let Err(e) = write_changes(&r.path, &ch) {
            ctx.log(format!("⚠ tags {}: {e}", file_name(&r.path)));
        }
        match move_file(&r.path, &r.new_path) {
            Ok(()) => {
                ok += 1;
                journal.push(MoveEntry { old: r.path.to_string_lossy().into(), new: r.new_path.to_string_lossy().into() });
                dirs.entry(r.path.parent().unwrap().to_path_buf()).or_default().insert(r.new_path.parent().unwrap().to_path_buf());
            }
            Err(e) => {
                bad += 1;
                ctx.log(format!("✘ {}: {e}", file_name(&r.path)));
            }
        }
        ctx.progress(n + 1, todo.len());
    }
    // συνοδευτικά αρχεία (cover.jpg, .lrc) ακολουθούν όταν άδειασε ο φάκελος
    for (sdir, dsts) in &dirs {
        if dsts.len() != 1 || !sdir.is_dir() {
            continue;
        }
        let ddir = dsts.iter().next().unwrap();
        if same_path(sdir, ddir) {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(sdir) else { continue };
        let entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        if entries.iter().any(|p| p.is_file() && is_audio(p)) {
            continue;
        }
        for p in entries.iter().filter(|p| p.is_file() && COMPANION_EXT.contains(&ext_of(p).as_str())) {
            let dp = ddir.join(p.file_name().unwrap());
            if !dp.exists() && move_file(p, &dp).is_ok() {
                journal.push(MoveEntry { old: p.to_string_lossy().into(), new: dp.to_string_lossy().into() });
            }
        }
    }
    if journal.iter().any(|j| Path::new(&j.old).parent() != Path::new(&j.new).parent()) {
        prune_empty_dirs(root);
    }
    journal_add("rename", &journal);
    (ok, bad)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filename_parsing() {
        let i = parse_filename(Path::new("/x/Solo Guy - Nice Record - 05 Lonely Road.mp3"));
        assert_eq!(
            (i.artist.as_str(), i.album.as_str(), i.track.as_str(), i.title.as_str()),
            ("Solo Guy", "Nice Record", "05", "Lonely Road")
        );
        let i = parse_filename(Path::new("Artist - 03 - Song.flac"));
        assert_eq!((i.artist.as_str(), i.track.as_str(), i.title.as_str()), ("Artist", "03", "Song"));
        let i = parse_filename(Path::new("Μόνο τίτλος.mp3"));
        assert_eq!(i.title, "Μόνο τίτλος");
    }

    #[test]
    fn name_building() {
        let i = Info { title: "Song".into(), artist: "A/B".into(), track: "3/12".into(), ..Default::default() };
        assert_eq!(build_name("{track} - {title}", &i), "03 - Song");
        assert_eq!(build_name("{track} - {album} - {title}", &i), "03 - Song");
        assert_eq!(build_name("{artist} - {title}", &i), "A_B - Song");
    }
}

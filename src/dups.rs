//! Εύρεση διπλοτύπων: ίδιο τραγούδι (tags + διάρκεια) ή ίδια bytes.
use regex::Regex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use crate::jobs::Ctx;
use crate::rename::parse_filename;
use crate::tags::Track;
use crate::util::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DupMode {
    Tags,
    Exact,
}

#[derive(Clone, Debug)]
pub struct DupGroup {
    pub label: String,
    pub keep: Track,
    pub dups: Vec<Track>,
}

static FEAT_BRACKET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\(\[]\s*(?:feat|ft|featuring)\b[^\)\]]*[\)\]]").unwrap());
static FEAT_TAIL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(?:feat|ft|featuring)\b\.?.*$").unwrap());

fn title_key(title: &str) -> String {
    let t = title.to_lowercase();
    let t = FEAT_BRACKET.replace_all(&t, "");
    let t = FEAT_TAIL.replace_all(&t, "");
    norm(&t)
}

/// Μεγαλύτερο = καλύτερο: lossless > bitrate > εξώφυλλο > πληρότητα tags > μέγεθος.
pub fn quality(t: &Track) -> (bool, u32, bool, usize, u64) {
    let filled =
        [&t.artist, &t.album, &t.title, &t.track, &t.year].iter().filter(|s| !s.is_empty()).count() + (!t.genres.is_empty()) as usize;
    (t.lossless, t.bitrate, t.has_cover, filled, t.size)
}

fn hash_file(p: &Path) -> std::io::Result<String> {
    let mut h = blake3::Hasher::new();
    h.update_reader(std::fs::File::open(p)?)?;
    Ok(h.finalize().to_hex().to_string())
}

pub fn find_duplicates(tracks: &[Track], mode: DupMode, ctx: &Ctx) -> Vec<DupGroup> {
    let mut groups: Vec<Vec<&Track>> = Vec::new();
    match mode {
        DupMode::Exact => {
            let mut by_size: HashMap<u64, Vec<&Track>> = HashMap::new();
            for t in tracks.iter().filter(|t| t.size > 0) {
                by_size.entry(t.size).or_default().push(t);
            }
            let cands: Vec<Vec<&Track>> = by_size.into_values().filter(|g| g.len() > 1).collect();
            let total: usize = cands.iter().map(|g| g.len()).sum();
            let mut n = 0;
            for g in cands {
                let mut by_hash: HashMap<String, Vec<&Track>> = HashMap::new();
                for t in g {
                    if ctx.cancelled() {
                        return Vec::new();
                    }
                    if let Ok(h) = hash_file(&t.path) {
                        by_hash.entry(h).or_default().push(t);
                    }
                    n += 1;
                    ctx.progress(n, total);
                }
                groups.extend(by_hash.into_values().filter(|v| v.len() > 1));
            }
        }
        DupMode::Tags => {
            let mut buckets: HashMap<(String, String), Vec<&Track>> = HashMap::new();
            for t in tracks {
                let g = parse_filename(&t.path);
                let artist = if t.artist.is_empty() { &g.artist } else { &t.artist };
                let title = if t.title.is_empty() { &g.title } else { &t.title };
                let (ak, tk) = (norm(artist), title_key(title));
                if !ak.is_empty() && !tk.is_empty() {
                    buckets.entry((ak, tk)).or_default().push(t);
                }
            }
            for mut g in buckets.into_values().filter(|g| g.len() > 1) {
                g.sort_by(|a, b| a.duration.total_cmp(&b.duration));
                let mut cluster = vec![g[0]];
                for t in g.into_iter().skip(1) {
                    let first = cluster[0].duration;
                    if first > 0.0 && t.duration > 0.0 && t.duration - first > 3.0 {
                        if cluster.len() > 1 {
                            groups.push(std::mem::take(&mut cluster));
                        }
                        cluster = vec![t];
                    } else {
                        cluster.push(t);
                    }
                }
                if cluster.len() > 1 {
                    groups.push(cluster);
                }
            }
        }
    }
    let mut out: Vec<DupGroup> = groups
        .into_iter()
        .map(|mut g| {
            g.sort_by(|a, b| quality(b).cmp(&quality(a)));
            let keep = g[0].clone();
            let label = format!(
                "{} – {}",
                if keep.artist.is_empty() { "?" } else { &keep.artist },
                if keep.title.is_empty() { keep.name() } else { keep.title.clone() }
            );
            DupGroup { label, keep, dups: g[1..].iter().map(|t| (*t).clone()).collect() }
        })
        .collect();
    out.sort_by_key(|g| g.label.to_lowercase());
    out
}

pub fn move_duplicates(paths: &[PathBuf], root: &Path, ctx: &Ctx) -> (usize, usize) {
    let dest_root = root.join("_Duplicates");
    let mut journal = Vec::new();
    let mut bad = 0;
    for p in paths {
        let rel = p.strip_prefix(root).map(|r| r.to_path_buf()).unwrap_or_else(|_| PathBuf::from(p.file_name().unwrap()));
        let dst = unique_path(&dest_root.join(rel));
        match move_file(p, &dst) {
            Ok(()) => journal.push(MoveEntry { old: p.to_string_lossy().into(), new: dst.to_string_lossy().into() }),
            Err(e) => {
                bad += 1;
                ctx.log(format!("✘ {}: {e}", file_name(p)));
            }
        }
    }
    journal_add("duplicates", &journal);
    (journal.len(), bad)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(path: &str, artist: &str, title: &str, dur: f64, lossless: bool, br: u32) -> Track {
        Track {
            path: path.into(),
            artist: artist.into(),
            title: title.into(),
            duration: dur,
            lossless,
            bitrate: br,
            ext: "x".into(),
            ..Default::default()
        }
    }

    #[test]
    fn groups_by_tags_and_keeps_best() {
        let tracks = vec![
            t("a.flac", "The Band", "Song One", 200.0, true, 900),
            t("b.mp3", "the band", "Song One (feat. Guest)", 200.5, false, 128),
            t("c.mp3", "The Band", "Song One", 260.0, false, 320), // live εκδοχή: άλλη διάρκεια
            t("d.mp3", "Other", "Song Two", 100.0, false, 320),
        ];
        let g = find_duplicates(&tracks, DupMode::Tags, &Ctx::headless());
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].keep.path, PathBuf::from("a.flac"));
        assert_eq!(g[0].dups.len(), 1);
        assert_eq!(g[0].dups[0].path, PathBuf::from("b.mp3"));
    }
}

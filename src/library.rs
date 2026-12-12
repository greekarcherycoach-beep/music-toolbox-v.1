//! Σάρωση φακέλου και στατιστικά βιβλιοθήκης.
use rayon::prelude::*;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::jobs::Ctx;
use crate::tags::{read_track, Track};
use crate::util::{is_audio, SKIP_DIRS};

pub fn scan_paths(folder: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = walkdir::WalkDir::new(folder)
        .into_iter()
        .filter_entry(|e| !(e.file_type().is_dir() && e.depth() > 0 && SKIP_DIRS.iter().any(|s| e.file_name().to_string_lossy() == *s)))
        .flatten()
        .filter(|e| e.file_type().is_file() && is_audio(e.path()))
        .map(|e| e.into_path())
        .collect();
    v.sort_by_key(|p| {
        (
            p.parent().map(|d| d.to_string_lossy().to_lowercase()).unwrap_or_default(),
            p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default(),
        )
    });
    v
}

pub fn scan_library(folder: &Path, ctx: &Ctx) -> Vec<Track> {
    let paths = scan_paths(folder);
    let n = paths.len();
    let done = AtomicUsize::new(0);
    let mut tracks: Vec<Track> = paths
        .par_iter()
        .filter_map(|p| {
            if ctx.cancelled() {
                return None;
            }
            let t = read_track(p);
            let i = done.fetch_add(1, Ordering::Relaxed) + 1;
            if i % 25 == 0 || i == n {
                ctx.progress(i, n);
            }
            Some(t)
        })
        .collect();
    tracks.sort_by_key(|t| (t.dir().to_string_lossy().to_lowercase(), t.name().to_lowercase()));
    tracks
}

#[derive(Default, Clone, Debug)]
pub struct Report {
    pub total: usize,
    pub size_gb: f64,
    pub formats: Vec<(String, usize)>,
    pub no_artist: usize,
    pub no_title: usize,
    pub no_album: usize,
    pub no_genre: usize,
    pub no_cover: usize,
    pub no_bpm: usize,
    pub no_key: usize,
    pub genres: usize,
    pub lossless: usize,
    pub low_mp3: usize,
}

pub fn report(tracks: &[Track]) -> Report {
    let mut fm: BTreeMap<String, usize> = BTreeMap::new();
    let mut genres = std::collections::HashSet::new();
    let mut r = Report { total: tracks.len(), ..Default::default() };
    for t in tracks {
        *fm.entry(t.ext.to_uppercase()).or_default() += 1;
        r.size_gb += t.size as f64 / 1024f64.powi(3);
        r.no_artist += t.artist.is_empty() as usize;
        r.no_title += t.title.is_empty() as usize;
        r.no_album += t.album.is_empty() as usize;
        r.no_genre += t.genres.is_empty() as usize;
        r.no_cover += (!t.has_cover) as usize;
        r.no_bpm += t.bpm.is_empty() as usize;
        r.no_key += t.key.is_empty() as usize;
        r.lossless += t.lossless as usize;
        r.low_mp3 += (t.ext == "mp3" && t.bitrate > 0 && t.bitrate < 300) as usize;
        genres.extend(t.genres.iter().cloned());
    }
    r.genres = genres.len();
    let mut f: Vec<_> = fm.into_iter().collect();
    f.sort_by(|a, b| b.1.cmp(&a.1));
    r.formats = f;
    r
}

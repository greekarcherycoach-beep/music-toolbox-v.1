//! Προσθήκη εξωφύλλων: από εικόνα του φακέλου και/ή από το internet.
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::jobs::Ctx;
use crate::online;
use crate::tags::{embed_cover, Track};
use crate::util::file_name;

const COVER_NAMES: &[&str] = &["cover", "folder", "front", "album", "albumart", "artwork", "thumb"];
const IMAGE_EXT: &[&str] = &["jpg", "jpeg", "png"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CoverMode {
    Folder,
    FolderOnline,
    Online,
}

#[derive(Default, Clone, Debug)]
pub struct CoverStats {
    pub added: usize,
    pub missing: usize,
    pub errors: usize,
}

fn sniff(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if data.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some("image/png")
    } else {
        None
    }
}

/// Μικραίνει εικόνες >1500px σε 1200px JPEG· οι υπόλοιπες μένουν αυτούσιες.
pub fn normalize_image(data: &[u8]) -> Option<(Vec<u8>, String)> {
    let mime = sniff(data)?;
    let img = image::load_from_memory(data).ok()?;
    let (w, h) = (img.width(), img.height());
    if w < 100 || h < 100 {
        return None;
    }
    if w.max(h) <= 1500 {
        return Some((data.to_vec(), mime.into()));
    }
    let small = img.resize(1200, 1200, image::imageops::FilterType::Lanczos3);
    let mut buf = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 90);
    enc.encode_image(&image::DynamicImage::ImageRgb8(small.to_rgb8())).ok()?;
    Some((buf, "image/jpeg".into()))
}

pub fn find_folder_image(dir: &Path) -> Option<PathBuf> {
    let mut images: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && IMAGE_EXT.contains(&crate::util::ext_of(p).as_str()))
        .collect();
    images.sort();
    for n in COVER_NAMES {
        if let Some(p) = images.iter().find(|p| p.file_stem().map(|s| s.to_string_lossy().to_lowercase()) == Some((*n).to_string())) {
            return Some(p.clone());
        }
    }
    images.into_iter().next()
}

pub fn cover_pass(tracks: &[Track], mode: CoverMode, replace: bool, dry: bool, ctx: &Ctx) -> CoverStats {
    let todo: Vec<&Track> = tracks.iter().filter(|t| replace || !t.has_cover).collect();
    let mut stats = CoverStats::default();
    let mut folder_cache: HashMap<PathBuf, Option<(Vec<u8>, String)>> = HashMap::new();
    let mut online_cache: HashMap<(String, String), Option<(Vec<u8>, String)>> = HashMap::new();
    let log = |s: String| ctx.log(s);
    for (i, t) in todo.iter().enumerate() {
        if ctx.cancelled() {
            ctx.log("Διακόπηκε.");
            break;
        }
        let mut found: Option<(Vec<u8>, String)> = None;
        let mut source = "";
        if mode != CoverMode::Online {
            let img = folder_cache
                .entry(t.dir())
                .or_insert_with(|| find_folder_image(&t.dir()).and_then(|p| std::fs::read(p).ok()).and_then(|d| normalize_image(&d)))
                .clone();
            if img.is_some() {
                found = img;
                source = "φάκελος";
            }
        }
        if found.is_none() && mode != CoverMode::Folder {
            let artist = if t.albumartist.is_empty() { t.artist.clone() } else { t.albumartist.clone() };
            let key = if t.album.is_empty() { (artist.clone(), t.title.clone()) } else { (artist.clone(), t.album.clone()) };
            let cached = online_cache
                .entry(key)
                .or_insert_with(|| online::find_cover(&artist, &t.album, &t.title, &log).and_then(|d| normalize_image(&d)))
                .clone();
            if cached.is_some() {
                found = cached;
                source = "internet";
            }
        }
        match found {
            None => {
                stats.missing += 1;
                ctx.log(format!("? {}: δεν βρέθηκε εξώφυλλο", t.name()));
            }
            Some((data, mime)) => {
                if dry {
                    stats.added += 1;
                    ctx.log(format!("• {}: θα προστεθεί εξώφυλλο ({source}, {} KB)", t.name(), data.len() / 1024));
                } else {
                    match embed_cover(&t.path, &data, &mime, replace) {
                        Ok(()) => {
                            stats.added += 1;
                            ctx.log(format!("✔ {}: εξώφυλλο από {source}", file_name(&t.path)));
                        }
                        Err(e) => {
                            stats.errors += 1;
                            ctx.log(format!("✘ {}: {e}", file_name(&t.path)));
                        }
                    }
                }
            }
        }
        ctx.progress(i + 1, todo.len());
    }
    stats
}

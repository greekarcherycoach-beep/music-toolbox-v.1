//! Ανάγνωση/εγγραφή tags και εξωφύλλων (lofty). Περιέχει και το μοντέλο `Track`.
use anyhow::{anyhow, Result};
use lofty::config::WriteOptions;
use lofty::file::{AudioFile, FileType, TaggedFile, TaggedFileExt};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::tag::{Accessor, ItemKey, Tag};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::util::{ext_of, first_int, LOSSLESS_EXT};

#[derive(Clone, Debug, Default)]
pub struct Track {
    pub path: PathBuf,
    pub ext: String,
    pub artist: String,
    pub albumartist: String,
    pub album: String,
    pub title: String,
    pub track: String,
    pub disc: String,
    pub year: String,
    pub genres: Vec<String>,
    pub bpm: String,
    pub key: String,
    pub energy: String,
    pub bitrate: u32,
    pub sample_rate: u32,
    pub duration: f64,
    pub size: u64,
    pub has_cover: bool,
    pub lossless: bool,
}

impl Track {
    pub fn name(&self) -> String {
        crate::util::file_name(&self.path)
    }
    pub fn dir(&self) -> PathBuf {
        self.path.parent().map(|p| p.to_path_buf()).unwrap_or_default()
    }
    pub fn genre(&self) -> String {
        self.genres.join("; ")
    }
}

/// Αλλαγές tags. `None` = δεν αγγίζεται, `Some("")` = διαγραφή του πεδίου.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TagChanges {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub albumartist: Option<String>,
    pub track: Option<String>,
    pub disc: Option<String>,
    pub year: Option<String>,
    pub genres: Option<Vec<String>>,
    pub bpm: Option<String>,
    pub key: Option<String>,
    pub energy: Option<String>,
}

impl TagChanges {
    pub fn is_empty(&self) -> bool {
        self.title.is_none()
            && self.artist.is_none()
            && self.album.is_none()
            && self.albumartist.is_none()
            && self.track.is_none()
            && self.disc.is_none()
            && self.year.is_none()
            && self.genres.is_none()
            && self.bpm.is_none()
            && self.key.is_none()
            && self.energy.is_none()
    }
}

impl Track {
    /// Οι τρέχουσες τιμές των πεδίων που θα αλλάξει το `ch` (για αναίρεση).
    pub fn snapshot(&self, ch: &TagChanges) -> TagChanges {
        let s = |o: &Option<String>, v: &str| o.as_ref().map(|_| v.to_string());
        TagChanges {
            title: s(&ch.title, &self.title),
            artist: s(&ch.artist, &self.artist),
            album: s(&ch.album, &self.album),
            albumartist: s(&ch.albumartist, &self.albumartist),
            track: s(&ch.track, &self.track),
            disc: s(&ch.disc, &self.disc),
            year: s(&ch.year, &self.year),
            genres: ch.genres.as_ref().map(|_| self.genres.clone()),
            bpm: s(&ch.bpm, &self.bpm),
            key: s(&ch.key, &self.key),
            energy: s(&ch.energy, &self.energy),
        }
    }
}

pub fn split_genres(raw: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in raw.split([';', '\0']) {
        let p = part.trim();
        if !p.is_empty() && !out.iter().any(|x| x == p) {
            out.push(p.to_string());
        }
    }
    out
}

const ENERGY_PREFIX: &str = "Energy ";

fn energy_from_comment(c: &str) -> String {
    for part in c.split(" - ") {
        let p = part.trim();
        if let Some(rest) = p.strip_prefix(ENERGY_PREFIX) {
            let d: String = rest.trim().chars().take_while(|c| c.is_ascii_digit()).collect();
            if !d.is_empty() {
                return d;
            }
        }
    }
    String::new()
}

fn comment_with_energy(existing: &str, energy: &str) -> String {
    let mut parts: Vec<String> = existing
        .split(" - ")
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty() && !(p.starts_with(ENERGY_PREFIX) && !energy_from_comment(p).is_empty()))
        .collect();
    if !energy.is_empty() {
        parts.push(format!("{ENERGY_PREFIX}{energy}"));
    }
    parts.join(" - ")
}

pub fn read_track(path: &Path) -> Track {
    let mut t = Track { path: path.to_path_buf(), ext: ext_of(path), ..Default::default() };
    t.size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let Ok(tagged) = lofty::read_from_path(path) else { return t };
    let props = tagged.properties();
    t.duration = props.duration().as_secs_f64();
    t.bitrate = props.audio_bitrate().unwrap_or(0);
    t.sample_rate = props.sample_rate().unwrap_or(0);
    if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
        let s = |o: Option<std::borrow::Cow<'_, str>>| o.map(|c| c.trim().to_string()).unwrap_or_default();
        t.title = s(tag.title());
        t.artist = s(tag.artist());
        t.album = s(tag.album());
        t.albumartist = tag.get_string(ItemKey::AlbumArtist).unwrap_or("").trim().to_string();
        t.track = tag.track().map(|n| n.to_string()).unwrap_or_default();
        t.disc = tag.disk().map(|n| n.to_string()).unwrap_or_default();
        t.year = tag.get_string(ItemKey::RecordingDate).or_else(|| tag.get_string(ItemKey::Year)).unwrap_or("").chars().take(4).collect();
        t.genres = tag.get_strings(ItemKey::Genre).flat_map(split_genres).collect();
        t.bpm = tag
            .get_string(ItemKey::IntegerBpm)
            .or_else(|| tag.get_string(ItemKey::Bpm))
            .unwrap_or("")
            .split('.')
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
        t.key = tag.get_string(ItemKey::InitialKey).unwrap_or("").trim().to_string();
        t.energy = energy_from_comment(tag.get_string(ItemKey::Comment).unwrap_or(""));
        t.has_cover = tag.picture_count() > 0;
    }
    t.lossless = LOSSLESS_EXT.contains(&t.ext.as_str()) || (matches!(t.ext.as_str(), "m4a" | "mp4") && t.bitrate >= 520);
    t
}

fn set_or_remove(tag: &mut Tag, key: ItemKey, v: &str) {
    tag.remove_key(key);
    if !v.is_empty() {
        tag.insert_text(key, v.to_string());
    }
}

/// Εξασφαλίζει ότι υπάρχει κύριο tag (WAV/AIFF → ID3v2, που υποστηρίζει όλα τα πεδία και εξώφυλλα).
fn ensure_tag(tagged: &mut TaggedFile) {
    if tagged.primary_tag().is_none() {
        let tt = match tagged.file_type() {
            FileType::Wav | FileType::Aiff => lofty::tag::TagType::Id3v2,
            _ => tagged.primary_tag_type(),
        };
        tagged.insert_tag(Tag::new(tt));
    }
}

pub fn write_changes(path: &Path, ch: &TagChanges) -> Result<()> {
    if ch.is_empty() {
        return Ok(());
    }
    let mut tagged = lofty::read_from_path(path)?;
    ensure_tag(&mut tagged);
    let tag = tagged.primary_tag_mut().ok_or_else(|| anyhow!("δεν υποστηρίζονται tags"))?;
    if let Some(v) = &ch.title {
        set_or_remove(tag, ItemKey::TrackTitle, v);
    }
    if let Some(v) = &ch.artist {
        set_or_remove(tag, ItemKey::TrackArtist, v);
    }
    if let Some(v) = &ch.album {
        set_or_remove(tag, ItemKey::AlbumTitle, v);
    }
    if let Some(v) = &ch.albumartist {
        set_or_remove(tag, ItemKey::AlbumArtist, v);
    }
    if let Some(v) = &ch.track {
        match first_int(v) {
            Some(n) if n > 0 => tag.set_track(n),
            _ => tag.remove_track(),
        }
    }
    if let Some(v) = &ch.disc {
        match first_int(v) {
            Some(n) if n > 0 => tag.set_disk(n),
            _ => tag.remove_disk(),
        }
    }
    if let Some(v) = &ch.year {
        set_or_remove(tag, ItemKey::RecordingDate, v);
    }
    if let Some(g) = &ch.genres {
        set_or_remove(tag, ItemKey::Genre, &g.join("; "));
    }
    if let Some(v) = &ch.bpm {
        tag.remove_key(ItemKey::Bpm);
        set_or_remove(tag, ItemKey::IntegerBpm, v);
    }
    if let Some(v) = &ch.key {
        set_or_remove(tag, ItemKey::InitialKey, v);
    }
    if let Some(v) = &ch.energy {
        let existing = tag.get_string(ItemKey::Comment).unwrap_or("").to_string();
        let new = comment_with_energy(&existing, v);
        set_or_remove(tag, ItemKey::Comment, &new);
    }
    tagged.save_to_path(path, write_options())?;
    Ok(())
}

pub fn write_options() -> WriteOptions {
    // ID3v2.3: η πιο συμβατή έκδοση (Windows, DJ λογισμικό, παλιές συσκευές)
    WriteOptions::default().use_id3v23(true)
}

// ------------------------------------------------------------------ εξώφυλλα
#[allow(dead_code)]
pub fn extract_cover(path: &Path) -> Option<(Vec<u8>, String)> {
    let tagged = lofty::read_from_path(path).ok()?;
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag())?;
    let pic = tag.get_picture_type(PictureType::CoverFront).or_else(|| tag.pictures().first())?;
    let mime = pic.mime_type().map(|m| m.to_string()).unwrap_or_else(|| "image/jpeg".into());
    Some((pic.data().to_vec(), mime))
}

fn mime_of(s: &str) -> MimeType {
    match s {
        "image/png" => MimeType::Png,
        _ => MimeType::Jpeg,
    }
}

pub fn embed_cover(path: &Path, data: &[u8], mime: &str, replace: bool) -> Result<()> {
    let mut tagged = lofty::read_from_path(path)?;
    ensure_tag(&mut tagged);
    let tag = tagged.primary_tag_mut().ok_or_else(|| anyhow!("δεν υποστηρίζονται tags"))?;
    if replace {
        while tag.get_picture_type(PictureType::CoverFront).is_some() {
            tag.remove_picture_type(PictureType::CoverFront);
        }
    } else if tag.picture_count() > 0 {
        return Ok(());
    }
    tag.push_picture(Picture::unchecked(data.to_vec()).pic_type(PictureType::CoverFront).mime_type(mime_of(mime)).build());
    tagged.save_to_path(path, write_options())?;
    Ok(())
}

// ------------------------------------------------------------------ αναίρεση αλλαγών tags
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct TagUndo {
    pub path: String,
    pub old: TagChanges,
}

/// Αναιρεί την τελευταία ομαδική αλλαγή tags (είδη / ανάλυση).
pub fn undo_tags(kind: &str) -> Option<(usize, usize)> {
    let entries: Vec<TagUndo> = crate::util::journal_pop(kind)?;
    let (mut ok, mut bad) = (0, 0);
    for e in &entries {
        if write_changes(Path::new(&e.path), &e.old).is_ok() {
            ok += 1;
        } else {
            bad += 1;
        }
    }
    Some((ok, bad))
}

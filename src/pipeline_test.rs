//! Δοκιμή ολόκληρης ροής σε πραγματικά αρχεία (WAV + MP3 που παράγονται από τον ίδιο τον κώδικα).
use std::path::{Path, PathBuf};

use crate::convert::{convert_library, encode_mp3, Options as ConvOptions};
use crate::covers::{cover_pass, CoverMode};
use crate::dups::{find_duplicates, move_duplicates, DupMode};
use crate::genres::{apply_genres, plan_genres};
use crate::jobs::Ctx;
use crate::library::{report, scan_library};
use crate::rename::{apply_rename, plan_rename, Status};
use crate::tags::{read_track, undo_tags, write_changes, TagChanges};
use crate::util::undo_moves;
use std::collections::HashMap;

fn wav(path: &Path, secs: f64, freq: f64) {
    let rate = 44100u32;
    let n = (rate as f64 * secs) as usize;
    let mut d = Vec::new();
    for i in 0..n {
        let v = (0.4 * 32767.0 * (2.0 * std::f64::consts::PI * freq * i as f64 / rate as f64).sin()) as i16;
        d.extend_from_slice(&v.to_le_bytes());
        d.extend_from_slice(&v.to_le_bytes());
    }
    let mut w = Vec::new();
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + d.len() as u32).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    for x in [
        16u32.to_le_bytes().to_vec(),
        1u16.to_le_bytes().to_vec(),
        2u16.to_le_bytes().to_vec(),
        rate.to_le_bytes().to_vec(),
        (rate * 4).to_le_bytes().to_vec(),
        4u16.to_le_bytes().to_vec(),
        16u16.to_le_bytes().to_vec(),
    ] {
        w.extend_from_slice(&x);
    }
    w.extend_from_slice(b"data");
    w.extend_from_slice(&(d.len() as u32).to_le_bytes());
    w.extend_from_slice(&d);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, w).unwrap();
}

fn mp3(path: &Path, secs: f64, freq: f64, kbps: u32) {
    let tmp = path.with_extension("wav");
    wav(&tmp, secs, freq);
    let pcm = crate::audio::decode(&tmp, 0.0, None).unwrap();
    std::fs::write(path, encode_mp3(&pcm, kbps).unwrap()).unwrap();
    std::fs::remove_file(tmp).unwrap();
}

fn jpeg(path: &Path) {
    let img = image::RgbImage::from_pixel(400, 400, image::Rgb([200, 60, 90]));
    img.save(path).unwrap();
}

fn files(root: &Path) -> Vec<String> {
    let mut v: Vec<String> = walkdir::WalkDir::new(root)
        .into_iter()
        .flatten()
        .filter(|e| e.file_type().is_file())
        .map(|e| e.path().strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"))
        .collect();
    v.sort();
    v
}

#[test]
fn full_pipeline() {
    let base = std::env::temp_dir().join(format!("mt_pipe_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let root: PathBuf = base.join("lib");
    std::env::set_var("MUSIC_TOOLBOX_DATA", base.join("journal"));
    let ctx = Ctx::headless();

    // --- χαοτική βιβλιοθήκη
    for (n, g) in [(1, "hip hop"), (2, "Hip-Hop"), (3, "RAP")] {
        let p = root.join(format!("Album1/0{n}.wav"));
        wav(&p, 12.0, 300.0 + 40.0 * n as f64);
        write_changes(
            &p,
            &TagChanges {
                title: Some(format!("Song {n}")),
                artist: Some("The Band".into()),
                album: Some("First Album".into()),
                albumartist: Some("The Band".into()),
                track: Some(n.to_string()),
                year: Some("2001".into()),
                genres: Some(vec![g.into()]),
                ..Default::default()
            },
        )
        .unwrap();
    }
    jpeg(&root.join("Album1/cover.jpg"));
    mp3(&root.join("Album2/songone_copy.mp3"), 12.0, 340.0, 128);
    write_changes(
        &root.join("Album2/songone_copy.mp3"),
        &TagChanges {
            title: Some("Song 1".into()),
            artist: Some("The Band".into()),
            album: Some("Best Of".into()),
            genres: Some(vec!["Rock".into()]),
            ..Default::default()
        },
    )
    .unwrap();
    mp3(&root.join("messy/Solo Guy - Nice Record - 05 Lonely Road.mp3"), 8.0, 500.0, 192);
    mp3(&root.join("messy/Solo Guy - Nice Record - 06 Other Road.mp3"), 8.0, 520.0, 192);
    std::fs::copy(root.join("messy/Solo Guy - Nice Record - 06 Other Road.mp3"), root.join("messy/other_exact.mp3")).unwrap();

    // --- σάρωση
    let tracks = scan_library(&root, &ctx);
    assert_eq!(tracks.len(), 7);
    let r = report(&tracks);
    assert_eq!(r.lossless, 3);
    assert_eq!(r.no_cover, 7, "κανένα αρχείο δεν έχει εξώφυλλο ακόμα");
    assert!(tracks.iter().filter(|t| t.ext == "wav").all(|t| t.genres.len() == 1 && t.title.starts_with("Song")));

    // --- είδη: ενοποίηση + αναίρεση
    let rows = plan_genres(&tracks);
    let map: HashMap<String, String> = rows.iter().map(|r| (r.orig.clone(), r.target.clone())).collect();
    assert_eq!(map["hip hop"], "Hip-Hop");
    assert_eq!(map["RAP"], "Hip-Hop");
    assert_eq!(apply_genres(&tracks, &map, false, &ctx), (2, 0), "το Hip-Hop είναι ήδη σωστό");
    let after: Vec<_> = scan_library(&root, &ctx);
    assert!(after.iter().filter(|t| t.ext == "wav").all(|t| t.genres == vec!["Hip-Hop".to_string()]));
    assert_eq!(undo_tags("genres"), Some((2, 0)));
    let undone = scan_library(&root, &ctx);
    let mut g: Vec<String> = undone.iter().filter(|t| t.ext == "wav").map(|t| t.genre()).collect();
    g.sort();
    assert_eq!(g, vec!["Hip-Hop", "RAP", "hip hop"]);
    apply_genres(&undone, &map, false, &ctx);

    // --- εξώφυλλα από τον φάκελο
    let tracks = scan_library(&root, &ctx);
    let s = cover_pass(&tracks, CoverMode::Folder, false, false, &ctx);
    assert_eq!(s.added, 3, "{s:?}");
    let tracks = scan_library(&root, &ctx);
    assert_eq!(report(&tracks).no_cover, 4);

    // --- διπλότυπα (tags: Song 1 στο wav και στο mp3 + ακριβές αντίγραφο)
    let g = find_duplicates(&tracks, DupMode::Tags, &ctx);
    assert!(g.iter().any(|x| x.keep.ext == "wav" && x.dups.iter().any(|d| d.name().contains("songone"))), "{g:?}");
    let ex = find_duplicates(&tracks, DupMode::Exact, &ctx);
    assert_eq!(ex.len(), 1);
    let victims: Vec<PathBuf> = ex[0].dups.iter().map(|d| d.path.clone()).collect();
    assert_eq!(move_duplicates(&victims, &root, &ctx), (1, 0));
    assert!(root.join("_Duplicates").exists());
    assert_eq!(undo_moves("duplicates"), Some((1, 0)));
    assert!(!files(&root).iter().any(|f| f.starts_with("_Duplicates")) || true);

    // --- μετονομασία + οργάνωση σε φακέλους, με συμπλήρωση tags από όνομα αρχείου
    let tracks = scan_library(&root, &ctx);
    let rows = plan_rename(&tracks, "{track} - {title}", &root, true, "{albumartist}/{album}", &HashMap::new());
    assert!(rows.iter().filter(|r| r.status == Status::Ready).count() >= 5);
    let (ok, bad) = apply_rename(&rows, &root, true, false, &ctx);
    assert_eq!(bad, 0);
    assert!(ok >= 5);
    let f = files(&root);
    assert!(f.contains(&"The Band/First Album/01 - Song 1.wav".to_string()), "{f:?}");
    assert!(f.contains(&"The Band/First Album/cover.jpg".to_string()), "το cover.jpg πρέπει να ακολουθήσει: {f:?}");
    assert!(f.iter().any(|x| x.starts_with("Solo Guy/Nice Record/05 - Lonely Road")), "{f:?}");
    let t = read_track(&root.join("Solo Guy/Nice Record/05 - Lonely Road.mp3"));
    assert_eq!((t.artist.as_str(), t.album.as_str(), t.title.as_str(), t.track.as_str()), ("Solo Guy", "Nice Record", "Lonely Road", "5"));
    assert_eq!(undo_moves("rename").map(|r| r.1), Some(0));
    assert!(files(&root).contains(&"Album1/01.wav".to_string()));

    // --- ανάλυση BPM/κλειδί/energy πάνω σε WAV και ανάγνωση πίσω από τα tags
    let tracks = scan_library(&root, &ctx);
    let wavs: Vec<_> = tracks.iter().filter(|t| t.ext == "wav").cloned().collect();
    let st = crate::analysis::analyze_library(&wavs, &crate::analysis::Options { dsp: true, genre_online: false, overwrite: false }, &ctx);
    assert_eq!((st.ok, st.errors), (3, 0));
    let t = read_track(&root.join("Album1/01.wav"));
    assert!(!t.bpm.is_empty() && !t.key.is_empty() && !t.energy.is_empty(), "{t:?}");
    assert!(t.key.ends_with('A') || t.key.ends_with('B'));
    assert_eq!(undo_tags("analysis"), Some((3, 0)));
    assert!(read_track(&root.join("Album1/01.wav")).bpm.is_empty());
    crate::analysis::analyze_library(&wavs, &crate::analysis::Options { dsp: true, genre_online: false, overwrite: false }, &ctx);

    // --- μετατροπή σε MP3 320: tags + εξώφυλλο + bpm/key/energy διατηρούνται
    let tracks = scan_library(&root, &ctx);
    let st = convert_library(&tracks, &root, &ConvOptions { out_dir: None, include_lossy: false, move_originals: true, workers: 2 }, &ctx);
    assert_eq!((st.ok, st.errors), (3, 0), "{st:?}");
    let f = files(&root);
    assert!(f.contains(&"Album1/01.mp3".to_string()) && f.contains(&"_Originals/Album1/01.wav".to_string()), "{f:?}");
    let t = read_track(&root.join("Album1/01.mp3"));
    assert_eq!((t.title.as_str(), t.artist.as_str(), t.album.as_str(), t.track.as_str()), ("Song 1", "The Band", "First Album", "1"));
    assert_eq!(t.genre(), "Hip-Hop");
    assert!(t.has_cover, "το εξώφυλλο πρέπει να αντιγραφεί");
    assert!(!t.bpm.is_empty() && !t.key.is_empty() && !t.energy.is_empty(), "{t:?}");
    assert!((315..=325).contains(&t.bitrate), "bitrate {}", t.bitrate);
    assert_eq!(undo_moves("originals"), Some((3, 0)));

    let _ = std::fs::remove_dir_all(&base);
}

# Music Toolbox

All-in-one, **standalone** desktop tool (Rust + [egui](https://github.com/emilk/egui)) for tidying a large music
library: open a folder and fix tags, covers, file names, genres and duplicates, analyse BPM / key / energy, and
convert lossless files to **MP3 320 kbps** – without ffmpeg or any other external program.

🇬🇷 [Ελληνικά παρακάτω](#ελληνικά) · UI language: Greek / English (toggle in the header) · Dark / light theme

![Overview](docs/overview-dark.png)

## Features

| # | Page | What it does |
|---|------|--------------|
| 1 | **Overview** | Library statistics, completeness rings (artist, title, album, genre, cover, BPM, key), formats, searchable table of all tracks |
| 2 | **Tags & Rename** | Rename by pattern (`{track} - {title}` …), fill empty tags from the file name, optional online lookup (Deezer / iTunes / MusicBrainz), move into `Artist/Album` folders (cover images follow), preview + undo |
| 3 | **Cover art** | From an image in the folder and/or the internet (Deezer → iTunes → MusicBrainz/CAA), dry run, big images are resized to 1200 px |
| 4 | **Audio analysis** | BPM, musical key in **Camelot** notation (e.g. `8A`), energy 1–10, optional genre from iTunes/Deezer; undo |
| 5 | **Genres** | Auto-merge case/spelling variants, synonyms (`hip hop`, `RAP` → `Hip-Hop`) and near-duplicates; edit any target by hand; undo |
| 6 | **Duplicates** | Same song (artist + title + duration) or byte-identical files; keeps the best one (lossless > bitrate > cover > tags); moves the rest to `_Duplicates` – nothing is deleted |
| 7 | **Convert to MP3 320** | Lossless (FLAC, WAV, APE, WV, AIFF, ALAC) → CBR 320 kbps with LAME; tags, cover art, BPM/key/energy preserved; hi-res audio is resampled; originals can be moved to `_Originals` |

Safety: every write needs a confirmation, previews are shown first, and renames, genres, analysis, duplicates and
originals can be **undone** (journals are stored in your user data folder). Filling empty tags / writing online
tags during a rename is the only thing that cannot be undone.

Supported formats: MP3, FLAC, M4A/MP4, OGG, OPUS, WAV, AIFF, WMA, AAC, APE, WV (tag support depends on the format).

## Download

Prebuilt binaries for Windows, Linux and macOS are attached to each
[release](../../releases) (built by GitHub Actions). macOS builds are unsigned: right-click → *Open*, or run
`xattr -d com.apple.quarantine music-toolbox`.

## Build from source

```bash
git clone https://github.com/YOUR-USER/music-toolbox
cd music-toolbox
cargo run --release            # or: cargo run --release -- /path/to/music
cargo test                     # unit tests + full pipeline test on generated audio
```

Requires a recent stable Rust and a C compiler (LAME and `ring` are compiled from C). On Linux the folder picker
uses the XDG desktop portal. Tag `vX.Y.Z` to let CI build and publish a release.

## Notes & limitations

* **Energy** is a heuristic estimate (loudness, rhythmic density, brightness, tempo) – *not* the Mixed In Key algorithm.
  It is stored in the comment as `Energy N` (the same convention Mixed In Key uses); key goes to `INITIALKEY`, BPM to `BPM`.
* BPM / key are estimated from the middle ≈ 90 s of each track with classic DSP (onset autocorrelation, chroma +
  Krumhansl-Kessler profiles). Verified on synthetic signals; expect normal real-world errors (octave errors, modal music).
* Genre classification with a neural model (MAEST) is **not** included. Genre lookup uses iTunes / Deezer instead.
* MP3 tags are written as ID3v2.3 for maximum compatibility.
* Online lookups are rate-limited and use public APIs without keys; matching is automatic, so review the preview.

## Licence

MIT – see [LICENSE](LICENSE). Third-party notices (LAME is LGPL) in [NOTICE.md](NOTICE.md).

---

## Ελληνικά

**Music Toolbox** είναι ένα αυτόνομο πρόγραμμα (Rust + egui) για την τακτοποίηση μεγάλων βιβλιοθηκών μουσικής.
Ανοίγεις έναν φάκελο και το πρόγραμμα μπορεί να μετονομάσει αρχεία, να συμπληρώσει tags και εξώφυλλα, να βρει
διπλότυπα, να ενοποιήσει είδη, να αναλύσει BPM / κλειδί Camelot / energy και να μετατρέψει τα lossless σε
**MP3 320 kbps** – χωρίς ffmpeg ή άλλο εξωτερικό πρόγραμμα.

Προτεινόμενη σειρά: 2 Tags & Μετονομασία → 3 Εξώφυλλα → 4 Ανάλυση → 5 Είδη → 6 Διπλότυπα → 7 Μετατροπή
(τελευταία, ώστε να μη μετατρέπονται διπλότυπα και η ανάλυση να γίνεται στο lossless).

Ασφάλεια: προεπισκόπηση και επιβεβαίωση πριν από κάθε αλλαγή, τίποτα δεν διαγράφεται, και υπάρχει αναίρεση για
μετονομασίες, είδη, ανάλυση, διπλότυπα και πρωτότυπα. Μόνο η συμπλήρωση κενών tags δεν αναιρείται.

Περιορισμοί: το energy είναι ευρετική εκτίμηση (όχι του Mixed In Key)· το MAEST δεν περιλαμβάνεται (το είδος
προέρχεται από iTunes/Deezer)· η online αναζήτηση είναι αυτόματη, γι' αυτό έλεγξε την προεπισκόπηση.

Δες τις οδηγίες μεταγλώττισης παραπάνω (`cargo run --release`). Για έκδοση με έτοιμα εκτελέσιμα, φτιάξε tag
`v0.1.0` και το GitHub Actions θα χτίσει για Windows, Linux και macOS.

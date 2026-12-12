//! Οι σελίδες (καρτέλες) της εφαρμογής.
use eframe::egui::{self, Align, Layout, RichText};
use egui_extras::{Column, TableBuilder};
use egui_phosphor::regular as ph;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::app::{color_for_pct, t, App, Confirm, Output};
use crate::covers::{cover_pass, CoverMode};
use crate::dups::{find_duplicates, move_duplicates, DupMode};
use crate::genres::{apply_genres, plan_genres};
use crate::rename::{apply_rename, plan_rename, Status, PRESETS};
use crate::util::{file_name, undo_moves};
use crate::widgets as w;
use crate::{analysis, convert, enrich, tags};

impl App {
    fn undo_msg(&mut self, ctx: &egui::Context, r: Option<(usize, usize)>) {
        let l = self.l();
        match r {
            None => self.status = t(l, "Δεν υπάρχει τίποτα για αναίρεση.", "Nothing to undo.").into(),
            Some((ok, bad)) => {
                self.status =
                    format!("{} {ok} · {} {bad}", t(l, "Αναίρεση: επαναφέρθηκαν", "Undo: restored"), t(l, "αποτυχίες", "failures"));
                self.logs.push(format!("=== {}", self.status));
                self.rescan(ctx);
            }
        }
    }

    // ================================================================== 1. Επισκόπηση
    pub fn page_overview(&mut self, ui: &mut egui::Ui) {
        let (p, l) = (self.pal, self.l());
        let ctx = ui.ctx().clone();
        w::title(
            ui,
            &p,
            ph::SQUARES_FOUR,
            t(l, "Επισκόπηση βιβλιοθήκης", "Library overview"),
            t(l, "Μια ματιά στην κατάσταση της μουσικής σου", "A quick look at the state of your music"),
        );
        if self.tracks.is_empty() {
            w::card(ui, &p, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(36.0);
                    ui.label(RichText::new(if self.busy() { ph::HOURGLASS } else { ph::FOLDER_OPEN }).size(64.0).color(p.accent));
                    ui.add_space(8.0);
                    if self.busy() {
                        ui.label(RichText::new(t(l, "Σάρωση σε εξέλιξη…", "Scanning…")).heading());
                    } else {
                        ui.label(RichText::new(t(l, "Άνοιξε έναν φάκελο με μουσική", "Open a folder with music")).heading());
                        ui.label(RichText::new(t(l, "ή σύρε και άφησέ τον εδώ", "or drag and drop it here")).color(p.muted));
                        ui.add_space(14.0);
                        if w::primary_button(ui, &p, &format!("{}  {}", ph::FOLDER_OPEN, t(l, "Επιλογή φακέλου", "Choose folder")))
                            .clicked()
                        {
                            if let Some(d) = rfd::FileDialog::new().pick_folder() {
                                self.open_folder(&ctx, d);
                            }
                        }
                    }
                    ui.add_space(36.0);
                });
            });
            return;
        }
        let r = self.report.clone();
        let n = r.total.max(1) as f32;
        ui.horizontal_wrapped(|ui| {
            w::stat_card(ui, &p, ph::MUSIC_NOTES, &r.total.to_string(), t(l, "αρχεία", "tracks"), p.accent);
            w::stat_card(ui, &p, ph::HARD_DRIVES, &format!("{:.1} GB", r.size_gb), t(l, "μέγεθος", "size"), p.teal);
            w::stat_card(ui, &p, ph::TAG, &r.genres.to_string(), t(l, "διαφορετικά είδη", "distinct genres"), p.violet);
            w::stat_card(ui, &p, ph::SWAP, &r.lossless.to_string(), t(l, "lossless για μετατροπή", "lossless to convert"), p.amber);
            if r.low_mp3 > 0 {
                w::stat_card(ui, &p, ph::WARNING, &r.low_mp3.to_string(), t(l, "MP3 κάτω από 300 kbps", "MP3 below 300 kbps"), p.red);
            }
        });
        ui.columns(2, |cols| {
            w::card(&mut cols[0], &p, |ui| {
                ui.label(RichText::new(t(l, "Πληρότητα βιβλιοθήκης", "Library completeness")).strong());
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let items = [
                        (t(l, "Καλλιτέχνης", "Artist"), r.no_artist),
                        (t(l, "Τίτλος", "Title"), r.no_title),
                        (t(l, "Άλμπουμ", "Album"), r.no_album),
                        (t(l, "Είδος", "Genre"), r.no_genre),
                        (t(l, "Εξώφυλλο", "Cover"), r.no_cover),
                        ("BPM", r.no_bpm),
                        (t(l, "Κλειδί", "Key"), r.no_key),
                    ];
                    for (label, missing) in items {
                        let frac = 1.0 - missing as f32 / n;
                        ui.allocate_ui(egui::vec2(82.0, 100.0), |ui| w::ring(ui, &p, frac, color_for_pct(&p, frac), label, 64.0));
                    }
                });
            });
            w::card(&mut cols[1], &p, |ui| {
                ui.label(RichText::new(t(l, "Μορφές αρχείων", "File formats")).strong());
                let max = r.formats.first().map(|f| f.1).unwrap_or(1);
                let colors = [p.accent, p.teal, p.violet, p.amber, p.green, p.red];
                for (i, (fmt, cnt)) in r.formats.iter().take(5).enumerate() {
                    w::bar_row(ui, &p, fmt, *cnt, max, colors[i % colors.len()]);
                }
            });
        });
        w::card(ui, &p, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(t(l, "Όλα τα αρχεία", "All tracks")).strong());
                ui.add(
                    egui::TextEdit::singleline(&mut self.filter)
                        .hint_text(format!("{} {}", ph::MAGNIFYING_GLASS, t(l, "Αναζήτηση…", "Search…")))
                        .desired_width(260.0),
                );
            });
            let f = self.filter.to_lowercase();
            let tracks = self.tracks.clone();
            let idx: Vec<usize> = if f.is_empty() {
                (0..tracks.len()).collect()
            } else {
                (0..tracks.len())
                    .filter(|&i| {
                        let t = &tracks[i];
                        t.name().to_lowercase().contains(&f)
                            || t.artist.to_lowercase().contains(&f)
                            || t.album.to_lowercase().contains(&f)
                            || t.title.to_lowercase().contains(&f)
                    })
                    .collect()
            };
            let h = (ui.available_height() - 40.0).max(160.0);
            TableBuilder::new(ui)
                .cell_layout(Layout::left_to_right(Align::Center))
                .striped(true)
                .resizable(true)
                .max_scroll_height(h)
                .column(Column::initial(250.0).clip(true))
                .column(Column::initial(140.0).clip(true))
                .column(Column::initial(150.0).clip(true))
                .column(Column::initial(160.0).clip(true))
                .column(Column::initial(110.0).clip(true))
                .column(Column::initial(46.0))
                .column(Column::initial(46.0))
                .column(Column::initial(56.0))
                .column(Column::initial(52.0))
                .column(Column::initial(52.0))
                .column(Column::remainder())
                .header(26.0, |mut h| {
                    for s in [
                        t(l, "Αρχείο", "File"),
                        t(l, "Καλλιτέχνης", "Artist"),
                        t(l, "Άλμπουμ", "Album"),
                        t(l, "Τίτλος", "Title"),
                        t(l, "Είδος", "Genre"),
                        "BPM",
                        t(l, "Κλειδί", "Key"),
                        "Energy",
                        t(l, "Μορφή", "Fmt"),
                        "kbps",
                        t(l, "Εξώφυλλο", "Cover"),
                    ] {
                        h.col(|ui| {
                            ui.label(RichText::new(s).strong().color(p.muted));
                        });
                    }
                })
                .body(|body| {
                    body.rows(24.0, idx.len(), |mut row| {
                        let t = &tracks[idx[row.index()]];
                        for s in [
                            t.name(),
                            t.artist.clone(),
                            t.album.clone(),
                            t.title.clone(),
                            t.genre(),
                            t.bpm.clone(),
                            t.key.clone(),
                            t.energy.clone(),
                            t.ext.to_uppercase(),
                            if t.bitrate > 0 { t.bitrate.to_string() } else { String::new() },
                        ] {
                            row.col(|ui| {
                                ui.label(s);
                            });
                        }
                        row.col(|ui| {
                            ui.label(if t.has_cover {
                                RichText::new(ph::CHECK_CIRCLE).color(p.green)
                            } else {
                                RichText::new(ph::X_CIRCLE).color(p.red)
                            });
                        });
                    });
                });
        });
    }

    // ================================================================== 2. Tags & Μετονομασία
    pub fn page_rename(&mut self, ui: &mut egui::Ui) {
        let (p, l) = (self.pal, self.l());
        let ctx = ui.ctx().clone();
        w::title(
            ui,
            &p,
            ph::TEXT_AA,
            t(l, "Tags & Μετονομασία", "Tags & Rename"),
            t(l, "Μετονομασία αρχείων, συμπλήρωση tags και οργάνωση σε φακέλους", "Rename files, fill tags and organise into folders"),
        );
        w::card(ui, &p, |ui| {
            ui.horizontal(|ui| {
                ui.label(t(l, "Μορφή ονόματος:", "File name pattern:"));
                ui.add(egui::TextEdit::singleline(&mut self.rename.pattern).desired_width(330.0));
                egui::ComboBox::from_id_salt("presets").selected_text(t(l, "Έτοιμα", "Presets")).show_ui(ui, |ui| {
                    for pr in PRESETS {
                        if ui.selectable_label(self.rename.pattern == *pr, *pr).clicked() {
                            self.rename.pattern = (*pr).to_string();
                        }
                    }
                });
            });
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.rename.organize, t(l, "Μετακίνηση σε φακέλους:", "Move into folders:"));
                ui.add_enabled(self.rename.organize, egui::TextEdit::singleline(&mut self.rename.folder_pattern).desired_width(260.0));
            });
            ui.checkbox(
                &mut self.rename.fill,
                t(
                    l,
                    "Συμπλήρωση κενών tags από το όνομα αρχείου (δεν αναιρείται)",
                    "Fill empty tags from the file name (cannot be undone)",
                ),
            );
            ui.checkbox(
                &mut self.rename.use_online,
                format!(
                    "{} {}",
                    ph::GLOBE,
                    t(
                        l,
                        "Online αναζήτηση στοιχείων (Deezer / iTunes / MusicBrainz) και εγγραφή στα tags",
                        "Online lookup (Deezer / iTunes / MusicBrainz) and write to tags"
                    )
                ),
            );
            w::hint(
                ui,
                &p,
                t(
                    l,
                    "Placeholders: {title} {artist} {album} {albumartist} {track} {disc} {year}",
                    "Placeholders: {title} {artist} {album} {albumartist} {track} {disc} {year}",
                ),
            );
            ui.horizontal(|ui| {
                if w::primary_button(ui, &p, &format!("{}  {}", ph::EYE, t(l, "Προεπισκόπηση", "Preview"))).clicked()
                    && !self.busy()
                    && self.need_library()
                {
                    let (tracks, root) = (self.tracks.clone(), self.folder.clone().unwrap_or_default());
                    let (pat, org, fp, online) =
                        (self.rename.pattern.clone(), self.rename.organize, self.rename.folder_pattern.clone(), self.rename.use_online);
                    let label = t(l, "Δημιουργία προεπισκόπησης…", "Building preview…").to_string();
                    self.spawn(&ctx, label, move |c| {
                        let info = if online { enrich::online_enrich(&tracks, 0.6, &c) } else { HashMap::new() };
                        Output::RenamePlan(plan_rename(&tracks, &pat, &root, org, &fp, &info), info)
                    });
                }
                let n = self.rename.rows.iter().filter(|r| r.checked && r.status == Status::Ready).count();
                if ui
                    .add_enabled(
                        n > 0 && !self.busy(),
                        egui::Button::new(format!("{}  {} ({n})", ph::CHECK, t(l, "Εφαρμογή στα επιλεγμένα", "Apply selected"))),
                    )
                    .clicked()
                {
                    self.confirm = Some(Confirm::Rename);
                }
                if ui.button(format!("{}  {}", ph::ARROW_COUNTER_CLOCKWISE, t(l, "Αναίρεση τελευταίας", "Undo last"))).clicked()
                    && !self.busy()
                {
                    let r = undo_moves("rename");
                    if let Some(root) = &self.folder {
                        crate::util::prune_empty_dirs(root);
                    }
                    self.undo_msg(&ctx, r);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(t(l, "Κανένα", "None")).clicked() {
                        self.rename.rows.iter_mut().for_each(|r| r.checked = false);
                    }
                    if ui.button(t(l, "Όλα", "All")).clicked() {
                        self.rename.rows.iter_mut().for_each(|r| r.checked = r.status == Status::Ready);
                    }
                });
            });
        });
        if self.rename.rows.is_empty() {
            w::empty_state(
                ui,
                &p,
                ph::EYE,
                t(l, "Πάτα «Προεπισκόπηση» για να δεις τι θα αλλάξει", "Press “Preview” to see what will change"),
            );
            return;
        }
        let root = self.folder.clone().unwrap_or_default();
        let h = ui.available_height() - 6.0;
        TableBuilder::new(ui)
            .cell_layout(Layout::left_to_right(Align::Center))
            .striped(true)
            .resizable(true)
            .max_scroll_height(h)
            .column(Column::exact(34.0))
            .column(Column::initial(380.0).clip(true))
            .column(Column::initial(460.0).clip(true))
            .column(Column::remainder())
            .header(26.0, |mut hd| {
                for s in ["", t(l, "Τρέχον", "Current"), t(l, "Νέο", "New"), t(l, "Κατάσταση", "Status")] {
                    hd.col(|ui| {
                        ui.label(RichText::new(s).strong().color(p.muted));
                    });
                }
            })
            .body(|body| {
                let rows = &mut self.rename.rows;
                body.rows(26.0, rows.len(), |mut row| {
                    let r = &mut rows[row.index()];
                    let rel = |x: &Path| x.strip_prefix(&root).unwrap_or(x).to_string_lossy().into_owned();
                    row.col(|ui| {
                        ui.add_enabled(r.status == Status::Ready, egui::Checkbox::without_text(&mut r.checked));
                    });
                    row.col(|ui| {
                        ui.label(rel(&r.path));
                    });
                    row.col(|ui| {
                        ui.label(if r.new_path.as_os_str().is_empty() { String::new() } else { rel(&r.new_path) });
                    });
                    row.col(|ui| {
                        let (txt, c) = match r.status {
                            Status::Ready if r.info.online => (t(l, "έτοιμο · online", "ready · online"), p.accent),
                            Status::Ready => (t(l, "έτοιμο", "ready"), p.green),
                            Status::Same => (t(l, "ίδιο", "unchanged"), p.muted),
                            Status::Conflict => (t(l, "σύγκρουση", "conflict"), p.red),
                            Status::Exists => (t(l, "υπάρχει ήδη", "exists"), p.red),
                            Status::Empty => (t(l, "κενό όνομα", "empty name"), p.amber),
                        };
                        w::pill(ui, txt, c);
                    });
                });
            });
    }

    // ================================================================== 3. Εξώφυλλα
    pub fn page_covers(&mut self, ui: &mut egui::Ui) {
        let (p, l) = (self.pal, self.l());
        let ctx = ui.ctx().clone();
        w::title(
            ui,
            &p,
            ph::IMAGE,
            t(l, "Εξώφυλλα", "Cover art"),
            t(l, "Ενσωμάτωση εξωφύλλων στα αρχεία", "Embed cover art into your files"),
        );
        w::card(ui, &p, |ui| {
            ui.label(
                RichText::new(format!("{} {}", self.report.no_cover, t(l, "αρχεία χωρίς εξώφυλλο", "tracks without cover art"))).strong(),
            );
            ui.add_space(4.0);
            ui.radio_value(
                &mut self.cover_mode,
                CoverMode::Folder,
                t(l, "Μόνο από εικόνα στον φάκελο (cover.jpg, folder.jpg…)", "Only from an image in the folder (cover.jpg, folder.jpg…)"),
            );
            ui.radio_value(
                &mut self.cover_mode,
                CoverMode::FolderOnline,
                t(
                    l,
                    "Από τον φάκελο και, αν λείπει, από το internet (προτείνεται)",
                    "From the folder, then from the internet (recommended)",
                ),
            );
            ui.radio_value(
                &mut self.cover_mode,
                CoverMode::Online,
                t(l, "Μόνο από το internet (Deezer → iTunes → MusicBrainz)", "Only from the internet (Deezer → iTunes → MusicBrainz)"),
            );
            ui.add_space(4.0);
            ui.checkbox(&mut self.cover_replace, t(l, "Αντικατάσταση υπαρχόντων εξωφύλλων", "Replace existing cover art"));
            w::hint(
                ui,
                &p,
                t(
                    l,
                    "Εικόνες μεγαλύτερες από 1500px μικραίνουν αυτόματα σε 1200px JPEG.",
                    "Images larger than 1500px are resized to a 1200px JPEG.",
                ),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button(format!("{}  {}", ph::FLASK, t(l, "Δοκιμή (χωρίς εγγραφή)", "Dry run (no changes)"))).clicked()
                    && !self.busy()
                    && self.need_library()
                {
                    let (tracks, mode, rep) = (self.tracks.clone(), self.cover_mode, self.cover_replace);
                    let label = t(l, "Δοκιμή εξωφύλλων…", "Cover art dry run…").to_string();
                    self.spawn(&ctx, label, move |c| {
                        let s = cover_pass(&tracks, mode, rep, true, &c);
                        Output::Message {
                            text: format!("Dry run: {} OK · {} missing · {} errors", s.added, s.missing, s.errors),
                            rescan: false,
                        }
                    });
                }
                if w::primary_button(ui, &p, &format!("{}  {}", ph::IMAGE, t(l, "Προσθήκη εξωφύλλων", "Add cover art"))).clicked()
                    && !self.busy()
                    && self.need_library()
                {
                    self.confirm = Some(Confirm::Covers);
                }
            });
        });
    }

    // ================================================================== 4. Ανάλυση ήχου
    pub fn page_analysis(&mut self, ui: &mut egui::Ui) {
        let (p, l) = (self.pal, self.l());
        let ctx = ui.ctx().clone();
        w::title(
            ui,
            &p,
            ph::WAVEFORM,
            t(l, "Ανάλυση ήχου", "Audio analysis"),
            t(l, "BPM, κλειδί Camelot, energy και είδος", "BPM, Camelot key, energy and genre"),
        );
        w::card(ui, &p, |ui| {
            ui.checkbox(
                &mut self.analysis.dsp,
                t(l, "BPM + κλειδί Camelot (π.χ. 8A) + energy 1–10", "BPM + Camelot key (e.g. 8A) + energy 1–10"),
            );
            ui.checkbox(
                &mut self.analysis.genre,
                format!(
                    "{} {}",
                    ph::GLOBE,
                    t(
                        l,
                        "Είδος από το internet (iTunes / Deezer) με βάση καλλιτέχνη + τίτλο",
                        "Genre from the internet (iTunes / Deezer) by artist + title"
                    )
                ),
            );
            ui.checkbox(
                &mut self.analysis.overwrite,
                t(
                    l,
                    "Αντικατάσταση υπαρχόντων τιμών (αλλιώς συμπληρώνονται μόνο τα κενά)",
                    "Overwrite existing values (otherwise only empty fields are filled)",
                ),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!(
                    "{} {} · {} {}",
                    self.report.no_bpm,
                    t(l, "χωρίς BPM", "without BPM"),
                    self.report.no_key,
                    t(l, "χωρίς κλειδί", "without key")
                ))
                .color(p.muted),
            );
            ui.add_space(4.0);
            w::hint(ui, &p, t(l, "Αναλύεται το μεσαίο κομμάτι κάθε τραγουδιού (≈90 δευτ.). Γράφεται σε BPM, INITIALKEY και στο comment ως «Energy N» (όπως το Mixed In Key).", "The middle ≈90 s of each track is analysed. Written to BPM, INITIALKEY and the comment as “Energy N” (like Mixed In Key)."));
            w::hint(
                ui,
                &p,
                t(
                    l,
                    "Το energy είναι ευρετική εκτίμηση – όχι ο αλγόριθμος του Mixed In Key. Το είδος μέσω MAEST δεν περιλαμβάνεται ακόμα.",
                    "Energy is a heuristic estimate – not the Mixed In Key algorithm. MAEST genre classification is not included yet.",
                ),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if w::primary_button(ui, &p, &format!("{}  {}", ph::PLAY, t(l, "Έναρξη ανάλυσης", "Start analysis"))).clicked()
                    && !self.busy()
                    && self.need_library()
                {
                    if self.analysis.dsp || self.analysis.genre {
                        self.confirm = Some(Confirm::Analysis);
                    }
                }
                if ui.button(format!("{}  {}", ph::ARROW_COUNTER_CLOCKWISE, t(l, "Αναίρεση τελευταίας", "Undo last"))).clicked()
                    && !self.busy()
                {
                    let r = tags::undo_tags("analysis");
                    self.undo_msg(&ctx, r);
                }
            });
        });
    }

    // ================================================================== 5. Είδη
    pub fn page_genres(&mut self, ui: &mut egui::Ui) {
        let (p, l) = (self.pal, self.l());
        let ctx = ui.ctx().clone();
        w::title(ui, &p, ph::TAG, t(l, "Είδη (Genres)", "Genres"), t(l, "Ενοποίηση ονομάτων ειδών", "Merge and normalise genre names"));
        w::card(ui, &p, |ui| {
            ui.horizontal(|ui| {
                if w::primary_button(
                    ui,
                    &p,
                    &format!("{}  {}", ph::MAGIC_WAND, t(l, "Ανάλυση / αυτόματη ενοποίηση", "Analyse / auto-merge")),
                )
                .clicked()
                    && self.need_library()
                {
                    self.genre_rows = plan_genres(&self.tracks);
                    self.status = format!("{} {}", self.genre_rows.len(), t(l, "είδη", "genres"));
                }
                let changes = self.genre_rows.iter().filter(|r| r.orig != r.target).count();
                if ui
                    .add_enabled(
                        changes > 0 && !self.busy(),
                        egui::Button::new(format!("{}  {} ({changes})", ph::CHECK, t(l, "Εφαρμογή", "Apply"))),
                    )
                    .clicked()
                {
                    self.confirm = Some(Confirm::Genres);
                }
                if ui.button(format!("{}  {}", ph::ARROW_COUNTER_CLOCKWISE, t(l, "Αναίρεση τελευταίας", "Undo last"))).clicked()
                    && !self.busy()
                {
                    let r = tags::undo_tags("genres");
                    self.undo_msg(&ctx, r);
                }
                ui.checkbox(&mut self.genre_first_only, t(l, "Μόνο ένα είδος ανά κομμάτι", "One genre per track"));
            });
            w::hint(
                ui,
                &p,
                t(
                    l,
                    "Μπορείς να πληκτρολογήσεις ό,τι όνομα θέλεις στη στήλη «Γίνεται».",
                    "Type any name you like in the “Becomes” column.",
                ),
            );
        });
        if self.genre_rows.is_empty() {
            w::empty_state(
                ui,
                &p,
                ph::MAGIC_WAND,
                t(l, "Πάτα «Ανάλυση» για να δεις τα είδη της βιβλιοθήκης", "Press “Analyse” to see your library's genres"),
            );
            return;
        }
        let h = ui.available_height() - 6.0;
        TableBuilder::new(ui)
            .cell_layout(Layout::left_to_right(Align::Center))
            .striped(true)
            .resizable(true)
            .max_scroll_height(h)
            .column(Column::initial(280.0).clip(true))
            .column(Column::exact(80.0))
            .column(Column::initial(300.0))
            .column(Column::remainder())
            .header(26.0, |mut hd| {
                for s in [t(l, "Είδος τώρα", "Current"), t(l, "Κομμάτια", "Tracks"), t(l, "Γίνεται", "Becomes"), t(l, "Λόγος", "Reason")]
                {
                    hd.col(|ui| {
                        ui.label(RichText::new(s).strong().color(p.muted));
                    });
                }
            })
            .body(|body| {
                let rows = &mut self.genre_rows;
                body.rows(30.0, rows.len(), |mut row| {
                    let r = &mut rows[row.index()];
                    row.col(|ui| {
                        ui.label(&r.orig);
                    });
                    row.col(|ui| {
                        ui.label(r.count.to_string());
                    });
                    row.col(|ui| {
                        let changed = r.orig != r.target;
                        let resp = ui.add(egui::TextEdit::singleline(&mut r.target).desired_width(270.0).text_color(if changed {
                            p.accent
                        } else {
                            p.text
                        }));
                        if resp.changed() {
                            r.reason = t(l, "χειροκίνητα", "manual").into();
                        }
                    });
                    row.col(|ui| {
                        if r.reason != "—" {
                            w::pill(ui, &r.reason, p.accent);
                        }
                    });
                });
            });
    }

    // ================================================================== 6. Διπλότυπα
    pub fn page_dups(&mut self, ui: &mut egui::Ui) {
        let (p, l) = (self.pal, self.l());
        let ctx = ui.ctx().clone();
        w::title(
            ui,
            &p,
            ph::COPY,
            t(l, "Διπλότυπα", "Duplicates"),
            t(l, "Κρατιέται το καλύτερο αρχείο, τα υπόλοιπα πάνε στο _Duplicates", "The best file is kept, the rest go to _Duplicates"),
        );
        w::card(ui, &p, |ui| {
            ui.radio_value(
                &mut self.dup_mode,
                DupMode::Tags,
                t(l, "Ίδιο τραγούδι (καλλιτέχνης + τίτλος + διάρκεια)", "Same song (artist + title + duration)"),
            );
            ui.radio_value(
                &mut self.dup_mode,
                DupMode::Exact,
                t(l, "Ακριβώς ίδια αρχεία (ίδιο περιεχόμενο)", "Exactly identical files (same content)"),
            );
            w::hint(
                ui,
                &p,
                t(
                    l,
                    "Κριτήριο ποιότητας: lossless > bitrate > εξώφυλλο > πλήρη tags. Τίποτα δεν διαγράφεται.",
                    "Quality order: lossless > bitrate > cover > complete tags. Nothing is deleted.",
                ),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if w::primary_button(ui, &p, &format!("{}  {}", ph::MAGNIFYING_GLASS, t(l, "Αναζήτηση", "Search"))).clicked()
                    && !self.busy()
                    && self.need_library()
                {
                    let (tracks, mode) = (self.tracks.clone(), self.dup_mode);
                    let label = t(l, "Αναζήτηση διπλοτύπων…", "Finding duplicates…").to_string();
                    self.spawn(&ctx, label, move |c| Output::Dups(find_duplicates(&tracks, mode, &c)));
                }
                let n = self.dup_checked.len();
                if ui
                    .add_enabled(
                        n > 0 && !self.busy(),
                        egui::Button::new(format!(
                            "{}  {} ({n})",
                            ph::FOLDER_SIMPLE_MINUS,
                            t(l, "Μετακίνηση στο _Duplicates", "Move to _Duplicates")
                        )),
                    )
                    .clicked()
                {
                    self.confirm = Some(Confirm::MoveDups);
                }
                if ui.button(format!("{}  {}", ph::ARROW_COUNTER_CLOCKWISE, t(l, "Αναίρεση τελευταίας", "Undo last"))).clicked()
                    && !self.busy()
                {
                    let r = undo_moves("duplicates");
                    self.undo_msg(&ctx, r);
                }
            });
        });
        if self.dup_groups.is_empty() {
            w::empty_state(ui, &p, ph::COPY, t(l, "Πάτα «Αναζήτηση» για να βρεθούν διπλότυπα", "Press “Search” to find duplicates"));
            return;
        }
        let groups = self.dup_groups.clone();
        let folder = self.folder.clone();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for (gi, g) in groups.iter().enumerate() {
                egui::CollapsingHeader::new(RichText::new(format!("{}  ({})", g.label, 1 + g.dups.len())).strong())
                    .id_salt(gi)
                    .default_open(true)
                    .show(ui, |ui| {
                        let info = |t: &tags::Track| {
                            let d = t.dir();
                            let rel = folder.as_ref().and_then(|f| d.strip_prefix(f).ok()).unwrap_or(&d).to_string_lossy().into_owned();
                            format!("{} · {} · {} kbps · {:.1} MB", t.ext.to_uppercase(), rel, t.bitrate, t.size as f64 / 1_048_576.0)
                        };
                        ui.horizontal(|ui| {
                            ui.add_space(26.0);
                            w::pill(ui, t(l, "κρατιέται", "keep"), p.green);
                            ui.label(RichText::new(g.keep.name()).strong());
                            ui.label(RichText::new(info(&g.keep)).color(p.muted));
                        });
                        for d in &g.dups {
                            ui.horizontal(|ui| {
                                let mut on = self.dup_checked.contains(&d.path);
                                if ui.checkbox(&mut on, "").changed() {
                                    if on {
                                        self.dup_checked.insert(d.path.clone());
                                    } else {
                                        self.dup_checked.remove(&d.path);
                                    }
                                }
                                w::pill(ui, t(l, "διπλότυπο", "duplicate"), p.amber);
                                ui.label(d.name());
                                ui.label(RichText::new(info(d)).color(p.muted));
                            });
                        }
                    });
            }
        });
    }

    // ================================================================== 7. Μετατροπή
    pub fn page_convert(&mut self, ui: &mut egui::Ui) {
        let (p, l) = (self.pal, self.l());
        let ctx = ui.ctx().clone();
        w::title(
            ui,
            &p,
            ph::SWAP,
            t(l, "Μετατροπή σε MP3 320 kbps", "Convert to MP3 320 kbps"),
            t(
                l,
                "Lossless → MP3 CBR 320, με tags και εξώφυλλο. Χωρίς ffmpeg.",
                "Lossless → MP3 CBR 320 with tags and cover art. No ffmpeg needed.",
            ),
        );
        let todo = self.tracks.iter().filter(|x| convert::should_convert(x, self.convert.lossy)).count();
        w::card(ui, &p, |ui| {
            ui.label(RichText::new(format!("{todo} {}", t(l, "αρχεία για μετατροπή", "files to convert"))).strong());
            ui.add_space(4.0);
            ui.radio_value(
                &mut self.convert.use_out_dir,
                false,
                t(l, "Το MP3 δίπλα στο αρχικό αρχείο", "Put the MP3 next to the original file"),
            );
            ui.horizontal(|ui| {
                ui.radio_value(
                    &mut self.convert.use_out_dir,
                    true,
                    t(l, "Σε ξεχωριστό φάκελο (ίδια δομή):", "In a separate folder (same structure):"),
                );
                ui.add_enabled(self.convert.use_out_dir, egui::TextEdit::singleline(&mut self.convert.out_dir).desired_width(320.0));
                if ui.button(ph::FOLDER_OPEN).clicked() {
                    if let Some(d) = rfd::FileDialog::new().pick_folder() {
                        self.convert.out_dir = d.to_string_lossy().into_owned();
                        self.convert.use_out_dir = true;
                    }
                }
            });
            ui.checkbox(
                &mut self.convert.move_orig,
                t(
                    l,
                    "Μετά την επιτυχία, μετακίνηση των πρωτοτύπων στο _Originals (δεν διαγράφονται)",
                    "After success, move originals to _Originals (not deleted)",
                ),
            );
            ui.checkbox(
                &mut self.convert.lossy,
                t(
                    l,
                    "Μετατροπή και lossy αρχείων (OGG/M4A/OPUS…) – δεν προτείνεται",
                    "Also convert lossy files (OGG/M4A/OPUS…) – not recommended",
                ),
            );
            ui.horizontal(|ui| {
                ui.label(t(l, "Παράλληλες μετατροπές:", "Parallel conversions:"));
                ui.add(egui::DragValue::new(&mut self.convert.workers).range(1..=32));
            });
            w::hint(ui, &p, t(l, "Τα MP3 δεν ξαναμετατρέπονται. Ήχος πάνω από 48 kHz μειώνεται αυτόματα στα 44.1/48 kHz. Πάνω από 2 κανάλια → στερεοφωνικό.", "MP3 files are never re-encoded. Audio above 48 kHz is resampled to 44.1/48 kHz. More than 2 channels → stereo."));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if w::primary_button(ui, &p, &format!("{}  {}", ph::PLAY, t(l, "Έναρξη μετατροπής", "Start conversion"))).clicked()
                    && !self.busy()
                    && self.need_library()
                {
                    if todo == 0 {
                        self.status = t(l, "Δεν υπάρχουν αρχεία για μετατροπή.", "Nothing to convert.").into();
                    } else {
                        self.confirm = Some(Confirm::Convert);
                    }
                }
                if ui.button(format!("{}  {}", ph::ARROW_COUNTER_CLOCKWISE, t(l, "Επαναφορά πρωτοτύπων", "Restore originals"))).clicked()
                    && !self.busy()
                {
                    let r = undo_moves("originals");
                    self.undo_msg(&ctx, r);
                }
            });
        });
    }

    // ================================================================== εκτέλεση μετά την επιβεβαίωση
    pub fn run_confirmed(&mut self, ctx: &egui::Context, kind: Confirm) {
        let l = self.l();
        let tracks = self.tracks.clone();
        let root: PathBuf = self.folder.clone().unwrap_or_default();
        match kind {
            Confirm::Rename => {
                let (rows, fill, online) = (self.rename.rows.clone(), self.rename.fill, self.rename.use_online);
                self.spawn(ctx, t(l, "Μετονομασία…", "Renaming…").into(), move |c| {
                    let (ok, bad) = apply_rename(&rows, &root, fill, online, &c);
                    Output::Message { text: format!("Rename: {ok} OK, {bad} errors"), rescan: true }
                });
            }
            Confirm::Covers => {
                let (mode, rep) = (self.cover_mode, self.cover_replace);
                self.spawn(ctx, t(l, "Εγγραφή εξωφύλλων…", "Writing cover art…").into(), move |c| {
                    let s = cover_pass(&tracks, mode, rep, false, &c);
                    Output::Message { text: format!("Covers: {} added, {} missing, {} errors", s.added, s.missing, s.errors), rescan: true }
                });
            }
            Confirm::Genres => {
                let map: HashMap<String, String> = self.genre_rows.iter().map(|r| (r.orig.clone(), r.target.clone())).collect();
                let fo = self.genre_first_only;
                self.spawn(ctx, t(l, "Εγγραφή ειδών…", "Writing genres…").into(), move |c| {
                    let (ok, bad) = apply_genres(&tracks, &map, fo, &c);
                    Output::Message { text: format!("Genres: {ok} changed, {bad} errors"), rescan: true }
                });
            }
            Confirm::Analysis => {
                let o = analysis::Options { dsp: self.analysis.dsp, genre_online: self.analysis.genre, overwrite: self.analysis.overwrite };
                self.spawn(ctx, t(l, "Ανάλυση ήχου…", "Analysing audio…").into(), move |c| {
                    let s = analysis::analyze_library(&tracks, &o, &c);
                    Output::Message { text: format!("Analysis: {} OK, {} skipped, {} errors", s.ok, s.skipped, s.errors), rescan: true }
                });
            }
            Confirm::MoveDups => {
                let paths: Vec<PathBuf> = self.dup_checked.iter().cloned().collect();
                self.dup_groups.clear();
                self.dup_checked.clear();
                self.spawn(ctx, t(l, "Μετακίνηση διπλοτύπων…", "Moving duplicates…").into(), move |c| {
                    let (ok, bad) = move_duplicates(&paths, &root, &c);
                    Output::Message { text: format!("Duplicates: {ok} moved, {bad} errors"), rescan: true }
                });
            }
            Confirm::Convert => {
                let o = convert::Options {
                    out_dir: if self.convert.use_out_dir && !self.convert.out_dir.trim().is_empty() {
                        Some(PathBuf::from(self.convert.out_dir.trim()))
                    } else {
                        None
                    },
                    include_lossy: self.convert.lossy,
                    move_originals: self.convert.move_orig,
                    workers: self.convert.workers,
                };
                self.spawn(ctx, t(l, "Μετατροπή σε MP3 320…", "Converting to MP3 320…").into(), move |c| {
                    let s = convert::convert_library(&tracks, &root, &o, &c);
                    Output::Message { text: format!("Convert: {} OK, {} skipped, {} errors", s.ok, s.skipped, s.errors), rescan: true }
                });
            }
        }
        let _ = file_name;
    }
}

//! Κύρια εφαρμογή: κατάσταση, εργασίες παρασκηνίου, διάταξη παραθύρου.
use eframe::egui::{self, Align, Color32, CornerRadius, Layout, Margin, RichText, Stroke, Vec2};
use egui_phosphor::regular as ph;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use crate::covers::CoverMode;
use crate::dups::{DupGroup, DupMode};
use crate::genres::GenreRow;
use crate::jobs::{Ctx, Msg};
use crate::library::{report, scan_library, Report};
use crate::rename::{Info, RenameRow, PRESETS};
use crate::tags::Track;
use crate::theme::{self, Palette};
use crate::widgets as w;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    El,
    En,
}

/// Επιλογή γλώσσας: ελληνικά ή αγγλικά.
pub fn t(l: Lang, el: &'static str, en: &'static str) -> &'static str {
    if l == Lang::El {
        el
    } else {
        en
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Overview,
    Rename,
    Covers,
    Analysis,
    Genres,
    Dups,
    Convert,
}

pub enum Output {
    Scan(Vec<Track>),
    RenamePlan(Vec<RenameRow>, HashMap<PathBuf, Info>),
    Dups(Vec<DupGroup>),
    Message { text: String, rescan: bool },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Confirm {
    Rename,
    Covers,
    Genres,
    Analysis,
    MoveDups,
    Convert,
}

pub struct JobState {
    pub label: String,
    pub progress: (usize, usize),
    pub cancel: Arc<AtomicBool>,
}

pub struct RenameState {
    pub pattern: String,
    pub organize: bool,
    pub folder_pattern: String,
    pub fill: bool,
    pub use_online: bool,
    pub rows: Vec<RenameRow>,
    pub online_info: HashMap<PathBuf, Info>,
}

pub struct AnalysisState {
    pub dsp: bool,
    pub genre: bool,
    pub overwrite: bool,
}

pub struct ConvertState {
    pub use_out_dir: bool,
    pub out_dir: String,
    pub move_orig: bool,
    pub lossy: bool,
    pub workers: usize,
}

pub struct App {
    pub pal: Palette,
    pub lang: Lang,
    pub dark: bool,
    pub tab: Tab,
    pub folder: Option<PathBuf>,
    pub tracks: Arc<Vec<Track>>,
    pub report: Report,
    pub filter: String,
    pub logs: Vec<String>,
    pub show_log: bool,
    pub confirm: Option<Confirm>,
    pub status: String,
    pub job: Option<JobState>,
    tx_msg: Sender<Msg>,
    rx_msg: Receiver<Msg>,
    tx_out: Sender<Output>,
    rx_out: Receiver<Output>,
    pub rename: RenameState,
    pub cover_mode: CoverMode,
    pub cover_replace: bool,
    pub analysis: AnalysisState,
    pub genre_rows: Vec<GenreRow>,
    pub genre_first_only: bool,
    pub dup_mode: DupMode,
    pub dup_groups: Vec<DupGroup>,
    pub dup_checked: HashSet<PathBuf>,
    pub convert: ConvertState,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let get = |k: &str| cc.storage.and_then(|s| s.get_string(k));
        let dark = get("dark").map(|v| v != "0").unwrap_or(true);
        let lang = if get("lang").as_deref() == Some("en") { Lang::En } else { Lang::El };
        theme::install_fonts(&cc.egui_ctx);
        let pal = Palette::of(dark);
        theme::apply(&cc.egui_ctx, &pal);
        let (tx_msg, rx_msg) = channel();
        let (tx_out, rx_out) = channel();
        let mut app = Self {
            pal,
            lang,
            dark,
            tab: Tab::Overview,
            folder: None,
            tracks: Arc::new(Vec::new()),
            report: Report::default(),
            filter: String::new(),
            logs: Vec::new(),
            show_log: false,
            confirm: None,
            status: String::new(),
            job: None,
            tx_msg,
            rx_msg,
            tx_out,
            rx_out,
            rename: RenameState {
                pattern: PRESETS[0].to_string(),
                organize: true,
                folder_pattern: "{albumartist}/{album}".into(),
                fill: true,
                use_online: false,
                rows: Vec::new(),
                online_info: HashMap::new(),
            },
            cover_mode: CoverMode::FolderOnline,
            cover_replace: false,
            analysis: AnalysisState { dsp: true, genre: false, overwrite: false },
            genre_rows: Vec::new(),
            genre_first_only: false,
            dup_mode: DupMode::Tags,
            dup_groups: Vec::new(),
            dup_checked: HashSet::new(),
            convert: ConvertState {
                use_out_dir: false,
                out_dir: String::new(),
                move_orig: false,
                lossy: false,
                workers: (std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2) / 2).max(1),
            },
        };
        // φάκελος από τη γραμμή εντολών (ή «Άνοιγμα με…»), αλλιώς ο τελευταίος που χρησιμοποιήθηκε
        let arg = std::env::args().nth(1).map(PathBuf::from).filter(|p| p.is_dir());
        if let Some(f) = arg.or_else(|| get("folder").map(PathBuf::from).filter(|p| p.is_dir())) {
            app.open_folder(&cc.egui_ctx, f);
        }
        app
    }

    pub fn l(&self) -> Lang {
        self.lang
    }

    // ------------------------------------------------------------------ εργασίες
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    pub fn spawn(&mut self, ctx: &egui::Context, label: String, f: impl FnOnce(Ctx) -> Output + Send + 'static) {
        if self.busy() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.job = Some(JobState { label: label.clone(), progress: (0, 0), cancel: cancel.clone() });
        self.status = label;
        let jc = Ctx::new(cancel, self.tx_msg.clone(), ctx.clone());
        let (tx, rc) = (self.tx_out.clone(), ctx.clone());
        std::thread::spawn(move || {
            let out = f(jc);
            let _ = tx.send(out);
            rc.request_repaint();
        });
    }

    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(m) = self.rx_msg.try_recv() {
            match m {
                Msg::Log(s) => {
                    self.logs.push(s);
                    if self.logs.len() > 5000 {
                        self.logs.drain(..1000);
                    }
                }
                Msg::Progress(i, n) => {
                    if let Some(j) = &mut self.job {
                        j.progress = (i, n);
                    }
                }
            }
        }
        while let Ok(o) = self.rx_out.try_recv() {
            self.job = None;
            let l = self.l();
            match o {
                Output::Scan(tracks) => {
                    self.report = report(&tracks);
                    self.tracks = Arc::new(tracks);
                    self.rename.rows.clear();
                    self.genre_rows.clear();
                    self.dup_groups.clear();
                    self.dup_checked.clear();
                    self.status = format!("{} {}", self.tracks.len(), t(l, "αρχεία στη βιβλιοθήκη", "files in library"));
                }
                Output::RenamePlan(rows, info) => {
                    self.rename.rows = rows;
                    self.rename.online_info = info;
                    self.status = t(l, "Η προεπισκόπηση είναι έτοιμη", "Preview ready").into();
                }
                Output::Dups(g) => {
                    self.dup_checked = g.iter().flat_map(|x| x.dups.iter().map(|d| d.path.clone())).collect();
                    self.status = format!("{} {}", t(l, "Ομάδες διπλοτύπων:", "Duplicate groups:"), g.len());
                    self.dup_groups = g;
                }
                Output::Message { text, rescan } => {
                    self.logs.push(format!("=== {text}"));
                    self.status = text;
                    if rescan {
                        self.rescan(ctx);
                    }
                }
            }
        }
    }

    pub fn open_folder(&mut self, ctx: &egui::Context, path: PathBuf) {
        self.folder = Some(path);
        self.logs.clear();
        self.rescan(ctx);
    }

    pub fn rescan(&mut self, ctx: &egui::Context) {
        let Some(folder) = self.folder.clone() else { return };
        let label = t(self.l(), "Σάρωση βιβλιοθήκης…", "Scanning library…").to_string();
        self.spawn(ctx, label, move |c| Output::Scan(scan_library(&folder, &c)));
    }

    pub fn need_library(&mut self) -> bool {
        if self.tracks.is_empty() {
            self.status = t(self.l(), "Άνοιξε πρώτα έναν φάκελο με μουσική.", "Open a music folder first.").into();
            return false;
        }
        true
    }

    // ------------------------------------------------------------------ διάταξη
    fn header(&mut self, ui: &mut egui::Ui) {
        let (p, l) = (self.pal, self.l());
        let ctx = ui.ctx().clone();
        ui.horizontal_centered(|ui| {
            ui.label(RichText::new(ph::MUSIC_NOTES).size(26.0).color(p.accent));
            ui.label(RichText::new("Music Toolbox").size(20.0).strong());
            ui.add_space(18.0);
            if w::primary_button(ui, &p, &format!("{}  {}", ph::FOLDER_OPEN, t(l, "Άνοιγμα φακέλου", "Open folder"))).clicked()
                && !self.busy()
            {
                if let Some(d) =
                    rfd::FileDialog::new().set_title(t(l, "Διάλεξε τον φάκελο της μουσικής σου", "Choose your music folder")).pick_folder()
                {
                    self.open_folder(&ctx, d);
                }
            }
            if ui
                .add_enabled(
                    self.folder.is_some() && !self.busy(),
                    egui::Button::new(format!("{}  {}", ph::ARROWS_CLOCKWISE, t(l, "Επανασάρωση", "Rescan"))),
                )
                .clicked()
            {
                self.rescan(&ctx);
            }
            if let Some(f) = &self.folder {
                ui.add_space(6.0);
                ui.label(RichText::new(format!("{}  {}", ph::FOLDER, f.display())).color(p.muted));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let theme_icon = if self.dark { ph::SUN } else { ph::MOON };
                if ui.button(theme_icon).on_hover_text(t(l, "Εναλλαγή θέματος", "Toggle theme")).clicked() {
                    self.dark = !self.dark;
                    self.pal = Palette::of(self.dark);
                    theme::apply(&ctx, &self.pal);
                }
                let lang_label = if l == Lang::El { "EL" } else { "EN" };
                if ui.button(format!("{}  {lang_label}", ph::TRANSLATE)).clicked() {
                    self.lang = if l == Lang::El { Lang::En } else { Lang::El };
                }
            });
        });
    }

    fn nav(&mut self, ui: &mut egui::Ui) {
        let (p, l) = (self.pal, self.l());
        ui.add_space(8.0);
        let items = [
            (Tab::Overview, ph::SQUARES_FOUR, "1", t(l, "Επισκόπηση", "Overview")),
            (Tab::Rename, ph::TEXT_AA, "2", t(l, "Tags & Μετονομασία", "Tags & Rename")),
            (Tab::Covers, ph::IMAGE, "3", t(l, "Εξώφυλλα", "Cover art")),
            (Tab::Analysis, ph::WAVEFORM, "4", t(l, "Ανάλυση ήχου", "Audio analysis")),
            (Tab::Genres, ph::TAG, "5", t(l, "Είδη (Genres)", "Genres")),
            (Tab::Dups, ph::COPY, "6", t(l, "Διπλότυπα", "Duplicates")),
            (Tab::Convert, ph::SWAP, "7", t(l, "Μετατροπή MP3 320", "Convert to MP3 320")),
        ];
        for (tab, icon, num, label) in items {
            let selected = self.tab == tab;
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 42.0), egui::Sense::click());
            let hovered = resp.hovered();
            if selected || hovered {
                ui.painter().rect_filled(rect, CornerRadius::same(10), if selected { p.accent_soft } else { p.card_hi });
            }
            if selected {
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(rect.min + Vec2::new(0.0, 9.0), Vec2::new(3.0, 24.0)),
                    CornerRadius::same(2),
                    p.accent,
                );
            }
            let col = if selected { p.accent } else { p.text };
            ui.painter().text(rect.min + Vec2::new(18.0, 21.0), egui::Align2::LEFT_CENTER, icon, egui::FontId::proportional(20.0), col);
            ui.painter().text(rect.min + Vec2::new(50.0, 21.0), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(14.5), col);
            ui.painter().text(rect.max - Vec2::new(14.0, 21.0), egui::Align2::RIGHT_CENTER, num, egui::FontId::proportional(11.0), p.muted);
            if resp.clicked() {
                self.tab = tab;
            }
        }
        ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
            ui.add_space(10.0);
            if !self.tracks.is_empty() {
                w::hint(ui, &p, &format!("{} {} · {:.1} GB", self.report.total, t(l, "αρχεία", "files"), self.report.size_gb));
            }
        });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        let (p, l) = (self.pal, self.l());
        ui.horizontal_centered(|ui| {
            if let Some(j) = &self.job {
                ui.spinner();
                let (i, n) = j.progress;
                let frac = if n > 0 { i as f32 / n as f32 } else { 0.0 };
                ui.add(egui::ProgressBar::new(frac).desired_width(260.0).fill(p.accent).text(if n > 0 {
                    format!("{i}/{n}")
                } else {
                    String::new()
                }));
                ui.label(RichText::new(&j.label).color(p.muted));
                if ui.button(format!("{}  {}", ph::STOP, t(l, "Διακοπή", "Stop"))).clicked() {
                    j.cancel.store(true, Ordering::Relaxed);
                }
            } else {
                ui.label(RichText::new(&self.status).color(p.muted));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let txt = format!("{}  {}", ph::LIST_BULLETS, t(l, "Καταγραφή", "Log"));
                if ui.selectable_label(self.show_log, txt).clicked() {
                    self.show_log = !self.show_log;
                }
            });
        });
    }

    fn log_panel(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        ui.horizontal(|ui| {
            if ui.small_button(ph::TRASH).clicked() {
                self.logs.clear();
            }
        });
        egui::ScrollArea::vertical().auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
            for line in &self.logs {
                let color = if line.starts_with('✘') {
                    p.red
                } else if line.starts_with('✔') {
                    p.green
                } else if line.starts_with("===") {
                    p.accent
                } else {
                    p.muted
                };
                ui.label(RichText::new(line).monospace().color(color));
            }
        });
    }

    fn confirm_modal(&mut self, ctx: &egui::Context) {
        let Some(kind) = self.confirm else { return };
        let (p, l) = (self.pal, self.l());
        let (title, text) = match kind {
            Confirm::Rename => (
                t(l, "Μετονομασία / οργάνωση", "Rename / organize"),
                t(
                    l,
                    "Θα μετονομαστούν ή θα μετακινηθούν τα επιλεγμένα αρχεία. Μπορείς να το αναιρέσεις.",
                    "The selected files will be renamed or moved. You can undo this.",
                ),
            ),
            Confirm::Covers => (
                t(l, "Εγγραφή εξωφύλλων", "Write cover art"),
                t(l, "Τα εξώφυλλα θα ενσωματωθούν στα αρχεία.", "Cover art will be embedded in the files."),
            ),
            Confirm::Genres => (
                t(l, "Εγγραφή ειδών", "Write genres"),
                t(
                    l,
                    "Τα νέα είδη θα γραφτούν στα tags. Μπορείς να το αναιρέσεις.",
                    "New genres will be written to the tags. You can undo this.",
                ),
            ),
            Confirm::Analysis => (
                t(l, "Ανάλυση και εγγραφή tags", "Analyze and write tags"),
                t(
                    l,
                    "Θα γραφτούν BPM, κλειδί, energy (και είδος αν το επέλεξες). Μπορείς να το αναιρέσεις.",
                    "BPM, key, energy (and genre if selected) will be written. You can undo this.",
                ),
            ),
            Confirm::MoveDups => (
                t(l, "Μετακίνηση διπλοτύπων", "Move duplicates"),
                t(
                    l,
                    "Τα επιλεγμένα διπλότυπα θα μετακινηθούν στον φάκελο _Duplicates (δεν διαγράφονται).",
                    "Selected duplicates will be moved to _Duplicates (not deleted).",
                ),
            ),
            Confirm::Convert => (
                t(l, "Μετατροπή σε MP3 320", "Convert to MP3 320"),
                t(l, "Τα lossless αρχεία θα μετατραπούν σε MP3 320 kbps.", "Lossless files will be converted to MP3 320 kbps."),
            ),
        };
        let mut decision = None;
        #[allow(deprecated)]
        let modal = egui::Modal::new(egui::Id::new("confirm"));
        modal.show(ctx, |ui| {
            ui.set_width(380.0);
            ui.label(RichText::new(title).heading().strong());
            ui.add_space(6.0);
            ui.label(text);
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if w::primary_button(ui, &p, t(l, "Συνέχεια", "Continue")).clicked() {
                    decision = Some(true);
                }
                if ui.button(t(l, "Ακύρωση", "Cancel")).clicked() {
                    decision = Some(false);
                }
            });
        });
        if let Some(go) = decision {
            self.confirm = None;
            if go {
                self.run_confirmed(ctx, kind);
            }
        }
    }

    fn handle_drop(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        for f in dropped {
            {
                let p = f.path().to_path_buf();
                let dir = if p.is_dir() { p } else { p.parent().map(|x| x.to_path_buf()).unwrap_or(p) };
                if dir.is_dir() && !self.busy() {
                    self.open_folder(ctx, dir);
                    break;
                }
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        self.handle_drop(&ctx);
        let p = self.pal;
        let bar = |m: i8| egui::Frame::new().fill(p.panel).inner_margin(Margin::symmetric(m, 6));

        egui::Panel::top("header").exact_size(60.0).frame(bar(18)).show(ui, |ui| self.header(ui));
        egui::Panel::left("nav")
            .exact_size(236.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(p.panel).stroke(Stroke::new(1.0, p.border)).inner_margin(Margin::symmetric(10, 6)))
            .show(ui, |ui| self.nav(ui));
        egui::Panel::bottom("status").exact_size(40.0).frame(bar(16)).show(ui, |ui| self.status_bar(ui));
        if self.show_log {
            egui::Panel::bottom("log")
                .resizable(true)
                .default_size(170.0)
                .frame(egui::Frame::new().fill(p.panel).inner_margin(Margin::same(10)))
                .show(ui, |ui| self.log_panel(ui));
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(p.bg).inner_margin(Margin::same(22))).show(ui, |ui| match self.tab {
            Tab::Overview => self.page_overview(ui),
            Tab::Rename => self.page_rename(ui),
            Tab::Covers => self.page_covers(ui),
            Tab::Analysis => self.page_analysis(ui),
            Tab::Genres => self.page_genres(ui),
            Tab::Dups => self.page_dups(ui),
            Tab::Convert => self.page_convert(ui),
        });
        self.confirm_modal(&ctx);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        storage.set_string("dark", if self.dark { "1" } else { "0" }.into());
        storage.set_string("lang", if self.lang == Lang::En { "en" } else { "el" }.into());
        if let Some(f) = &self.folder {
            storage.set_string("folder", f.to_string_lossy().into_owned());
        }
    }
}

pub fn color_for_pct(p: &Palette, frac: f32) -> Color32 {
    if frac >= 0.9 {
        p.green
    } else if frac >= 0.6 {
        p.teal
    } else if frac >= 0.3 {
        p.amber
    } else {
        p.red
    }
}

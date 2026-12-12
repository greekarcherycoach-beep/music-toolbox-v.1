//! Επικοινωνία εργασιών παρασκηνίου με το GUI: log, πρόοδος, ακύρωση.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;

pub enum Msg {
    Log(String),
    Progress(usize, usize),
}

#[derive(Clone)]
pub struct Ctx {
    cancel: Arc<AtomicBool>,
    tx: Option<Sender<Msg>>,
    repaint: Option<eframe::egui::Context>,
}

impl Ctx {
    pub fn new(cancel: Arc<AtomicBool>, tx: Sender<Msg>, repaint: eframe::egui::Context) -> Self {
        Self { cancel, tx: Some(tx), repaint: Some(repaint) }
    }
    /// Για δοκιμές / χρήση χωρίς GUI.
    #[allow(dead_code)]
    pub fn headless() -> Self {
        Self { cancel: Arc::new(AtomicBool::new(false)), tx: None, repaint: None }
    }
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
    pub fn log(&self, s: impl Into<String>) {
        let s = s.into();
        match &self.tx {
            Some(tx) => {
                let _ = tx.send(Msg::Log(s));
                self.wake();
            }
            None => eprintln!("{s}"),
        }
    }
    pub fn progress(&self, i: usize, n: usize) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Msg::Progress(i, n));
            self.wake();
        }
    }
    fn wake(&self) {
        if let Some(c) = &self.repaint {
            c.request_repaint();
        }
    }
}

//! Ανάλυση ήχου σε καθαρή Rust: BPM, κλειδί (Camelot), energy 1–10 και είδος online.
use anyhow::{anyhow, Result};
use rayon::prelude::*;
use rustfft::{num_complex::Complex, FftPlanner};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use crate::audio::{decode, resample_avg};
use crate::jobs::Ctx;
use crate::tags::{write_changes, TagChanges, TagUndo, Track};
use crate::util::{file_name, journal_add};

pub const SR: u32 = 22050;
const PITCHES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const KK_MAJOR: [f64; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
const KK_MINOR: [f64; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];

#[derive(Clone, Debug)]
pub struct Dsp {
    pub bpm: u32,
    pub key: String,
    pub key_name: String,
    pub key_conf: f64,
    pub energy: u32,
}

/// pc: 0=C … 11=B. Επιστρέφει π.χ. "8B" (C major) ή "8A" (A minor).
pub fn camelot(pc: usize, minor: bool) -> String {
    let major_pc = if minor { (pc + 3) % 12 } else { pc };
    let number = (8 + 7 * major_pc - 1) % 12 + 1;
    format!("{number}{}", if minor { 'A' } else { 'B' })
}

// ------------------------------------------------------------------ STFT
fn hann(n: usize) -> Vec<f32> {
    (0..n).map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / n as f32).cos()).collect()
}

fn stft_mag(x: &[f32], n_fft: usize, hop: usize) -> Vec<Vec<f32>> {
    if x.len() < n_fft {
        return Vec::new();
    }
    let fft = FftPlanner::<f32>::new().plan_fft_forward(n_fft);
    let win = hann(n_fft);
    let mut buf = vec![Complex::new(0.0f32, 0.0); n_fft];
    let mut out = Vec::new();
    let mut pos = 0;
    while pos + n_fft <= x.len() {
        for i in 0..n_fft {
            buf[i] = Complex::new(x[pos + i] * win[i], 0.0);
        }
        fft.process(&mut buf);
        out.push(buf[..n_fft / 2 + 1].iter().map(|c| c.norm()).collect());
        pos += hop;
    }
    out
}

// ------------------------------------------------------------------ BPM
const HOP: usize = 512;
const NFFT: usize = 1024;

fn onset_envelope(x: &[f32]) -> (Vec<f32>, Vec<Vec<f32>>) {
    let mags = stft_mag(x, NFFT, HOP);
    let maxbin = (8000.0 / (SR as f32 / NFFT as f32)) as usize;
    let mut env = vec![0.0f32; mags.len()];
    for f in 1..mags.len() {
        let mut flux = 0.0;
        for k in 0..maxbin.min(mags[f].len()) {
            let d = (1.0 + 100.0 * mags[f][k]).ln() - (1.0 + 100.0 * mags[f - 1][k]).ln();
            if d > 0.0 {
                flux += d;
            }
        }
        env[f] = flux;
    }
    (env, mags)
}

fn env_at(env: &[f32], t: f64) -> f64 {
    let i = t.floor();
    if i < 0.0 || (i as usize) + 1 >= env.len() {
        return 0.0;
    }
    let (a, b) = (env[i as usize] as f64, env[i as usize + 1] as f64);
    a + (b - a) * (t - i)
}

pub fn detect_bpm(env: &[f32]) -> Option<u32> {
    if env.len() < 200 {
        return None;
    }
    let fps = SR as f64 / HOP as f64;
    let mean = env.iter().sum::<f32>() / env.len() as f32;
    let e: Vec<f64> = env.iter().map(|v| (*v - mean) as f64).collect();
    // ελαφρύ «γλίστρημα» των κορυφών ώστε να ταιριάζουν και σε κλασματικά lags
    let sm: Vec<f64> = (0..e.len()).map(|i| 0.25 * e[i.saturating_sub(1)] + 0.5 * e[i] + 0.25 * e[(i + 1).min(e.len() - 1)]).collect();
    let ef: Vec<f32> = sm.iter().map(|v| *v as f32).collect();
    let ac = |lag: f64| -> f64 {
        let n = sm.len() - lag.ceil() as usize - 1;
        (0..n).map(|t| sm[t] * env_at(&ef, t as f64 + lag)).sum::<f64>() / n as f64
    };
    let mut best = (f64::MIN, 0.0f64);
    let mut lag = fps * 60.0 / 200.0;
    while lag <= fps * 60.0 / 60.0 {
        let bpm = 60.0 * fps / lag;
        let prior = (-0.5 * (bpm / 120.0).log2().powi(2)).exp();
        let sc = ac(lag) * prior;
        if sc > best.0 {
            best = (sc, lag);
        }
        lag += 0.25;
    }
    if best.1 == 0.0 {
        return None;
    }
    let rough = 60.0 * fps / best.1;
    // λεπτομερής αναζήτηση: τρένο παλμών με μέγιστο άθροισμα ενέργειας
    let mut top = (f64::MIN, rough);
    let mut bpm = rough * 0.96;
    while bpm <= rough * 1.04 {
        let p = fps * 60.0 / bpm;
        let mut phase = 0.0;
        while phase < p {
            let (mut sum, mut n) = (0.0, 0);
            let mut t = phase;
            while t < env.len() as f64 - 1.0 {
                sum += env_at(env, t);
                n += 1;
                t += p;
            }
            let score = sum / n.max(1) as f64;
            if score > top.0 {
                top = (score, bpm);
            }
            phase += 0.5;
        }
        bpm += 0.1;
    }
    let mut b = top.1;
    while b < 70.0 {
        b *= 2.0;
    }
    while b > 180.0 {
        b /= 2.0;
    }
    Some(b.round() as u32)
}

// ------------------------------------------------------------------ Κλειδί
fn pearson(a: &[f64], b: &[f64]) -> f64 {
    let (ma, mb) = (a.iter().sum::<f64>() / a.len() as f64, b.iter().sum::<f64>() / b.len() as f64);
    let (mut num, mut da, mut db) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        num += (x - ma) * (y - mb);
        da += (x - ma).powi(2);
        db += (y - mb).powi(2);
    }
    if da <= 0.0 || db <= 0.0 {
        0.0
    } else {
        num / (da.sqrt() * db.sqrt())
    }
}

fn chroma_from_spectrum(spec: &[f64], n_fft: usize, tuning: f64) -> [f64; 12] {
    let mut ch = [0.0; 12];
    let df = SR as f64 / n_fft as f64;
    for (k, m) in spec.iter().enumerate() {
        let f = k as f64 * df;
        if !(65.0..=2100.0).contains(&f) {
            continue;
        }
        let midi = 69.0 + 12.0 * (f / 440.0).log2() - tuning;
        let r = midi.round();
        if (midi - r).abs() > 0.35 {
            continue;
        }
        ch[(r as i64).rem_euclid(12) as usize] += m;
    }
    ch
}

pub struct KeyResult {
    pub camelot: String,
    pub name: String,
    pub confidence: f64,
}

pub fn detect_key(x: &[f32]) -> Option<KeyResult> {
    const N: usize = 8192;
    let mags = stft_mag(x, N, N / 2);
    if mags.is_empty() {
        return None;
    }
    let mut spec = vec![0.0f64; N / 2 + 1];
    for fr in &mags {
        for (s, m) in spec.iter_mut().zip(fr) {
            *s += (*m as f64).sqrt();
        }
    }
    let mut best: Option<(f64, usize, bool, f64)> = None; // (corr, pc, minor, second)
    for tuning in [-0.3, -0.15, 0.0, 0.15, 0.3] {
        let ch = chroma_from_spectrum(&spec, N, tuning);
        let mut scores: Vec<(f64, usize, bool)> = Vec::new();
        for (minor, prof) in [(false, &KK_MAJOR), (true, &KK_MINOR)] {
            for pc in 0..12 {
                let rot: Vec<f64> = (0..12).map(|i| prof[(i + 12 - pc) % 12]).collect();
                scores.push((pearson(&ch, &rot), pc, minor));
            }
        }
        scores.sort_by(|a, b| b.0.total_cmp(&a.0));
        if best.map_or(true, |b| scores[0].0 > b.0) {
            best = Some((scores[0].0, scores[0].1, scores[0].2, scores[1].0));
        }
    }
    let (c, pc, minor, second) = best?;
    if !c.is_finite() || c <= 0.0 {
        return None;
    }
    Some(KeyResult {
        camelot: camelot(pc, minor),
        name: format!("{} {}", PITCHES[pc], if minor { "minor" } else { "major" }),
        confidence: c - second,
    })
}

// ------------------------------------------------------------------ Energy (ευρετική)
/// Εκτίμηση 1–10 από ένταση, ρυθμική πυκνότητα, φωτεινότητα και ταχύτητα.
/// ΔΕΝ είναι ο αλγόριθμος του Mixed In Key (είναι κλειστός).
pub fn detect_energy(x: &[f32], env: &[f32], mags: &[Vec<f32>], bpm: Option<u32>) -> u32 {
    let rms = (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt();
    let loud = ((20.0 * (rms + 1e-9).log10() + 32.0) / 24.0).clamp(0.0, 1.0);
    let dens = ((env.iter().sum::<f32>() as f64 / env.len().max(1) as f64 / 10.0) - 0.0).clamp(0.0, 1.0);
    let df = SR as f64 / NFFT as f64;
    let cent = if mags.is_empty() {
        0.0
    } else {
        let mut acc = 0.0;
        for fr in mags {
            let (mut num, mut den) = (0.0, 1e-9);
            for (k, m) in fr.iter().enumerate() {
                num += k as f64 * df * *m as f64;
                den += *m as f64;
            }
            acc += num / den;
        }
        ((acc / mags.len() as f64 - 1000.0) / 3500.0).clamp(0.0, 1.0)
    };
    let tempo = ((bpm.unwrap_or(110) as f64 - 70.0) / 110.0).clamp(0.0, 1.0);
    let score = 0.40 * loud + 0.25 * dens + 0.20 * cent + 0.15 * tempo;
    (1.0 + 9.0 * score).round() as u32
}

pub fn analyze_samples(x: &[f32]) -> Result<Dsp> {
    if x.len() < SR as usize * 5 {
        return Err(anyhow!("πολύ μικρός ήχος για ανάλυση"));
    }
    let (env, mags) = onset_envelope(x);
    let bpm = detect_bpm(&env);
    let key = detect_key(x);
    let energy = detect_energy(x, &env, &mags, bpm);
    Ok(Dsp {
        bpm: bpm.unwrap_or(0),
        key: key.as_ref().map(|k| k.camelot.clone()).unwrap_or_default(),
        key_name: key.as_ref().map(|k| k.name.clone()).unwrap_or_default(),
        key_conf: key.as_ref().map(|k| k.confidence).unwrap_or(0.0),
        energy,
    })
}

pub fn analyze_dsp(path: &Path, duration: f64) -> Result<Dsp> {
    let seconds = 90.0;
    let start = if duration > seconds { duration / 2.0 - seconds / 2.0 } else { 0.0 };
    let pcm = decode(path, start, Some(seconds))?;
    let mono = resample_avg(&pcm.mono(), pcm.rate, SR);
    analyze_samples(&mono)
}

// ------------------------------------------------------------------ βιβλιοθήκη
#[derive(Clone, Debug)]
pub struct Options {
    pub dsp: bool,
    pub genre_online: bool,
    pub overwrite: bool,
}

#[derive(Default, Clone, Debug)]
pub struct Stats {
    pub ok: usize,
    pub skipped: usize,
    pub errors: usize,
}

pub fn analyze_library(tracks: &[Track], opts: &Options, ctx: &Ctx) -> Stats {
    let done = AtomicUsize::new(0);
    let journal: Mutex<Vec<TagUndo>> = Mutex::new(Vec::new());
    let stats = Mutex::new(Stats::default());
    let n = tracks.len();
    tracks.par_iter().for_each(|t| {
        if ctx.cancelled() {
            return;
        }
        let want_dsp = opts.dsp && (opts.overwrite || t.bpm.is_empty() || t.key.is_empty() || t.energy.is_empty());
        let want_genre = opts.genre_online && (opts.overwrite || t.genres.is_empty());
        if !(want_dsp || want_genre) {
            stats.lock().unwrap().skipped += 1;
        } else {
            let mut ch = TagChanges::default();
            let mut notes: Vec<String> = Vec::new();
            let mut failed = None;
            if want_dsp {
                match analyze_dsp(&t.path, t.duration) {
                    Ok(r) => {
                        if r.bpm > 0 && (opts.overwrite || t.bpm.is_empty()) {
                            ch.bpm = Some(r.bpm.to_string());
                        }
                        if !r.key.is_empty() && (opts.overwrite || t.key.is_empty()) {
                            ch.key = Some(r.key.clone());
                        }
                        if opts.overwrite || t.energy.is_empty() {
                            ch.energy = Some(r.energy.to_string());
                        }
                        notes.push(format!(
                            "{} BPM · {} ({}, βεβαιότητα {:.2}) · energy {}",
                            r.bpm, r.key, r.key_name, r.key_conf, r.energy
                        ));
                    }
                    Err(e) => failed = Some(e.to_string()),
                }
            }
            if want_genre && failed.is_none() {
                let artist = if t.artist.is_empty() { &t.albumartist } else { &t.artist };
                if !artist.is_empty() && !t.title.is_empty() {
                    match crate::online::genre_for(artist, &t.title) {
                        Some(g) => {
                            notes.push(format!("είδος: {g}"));
                            ch.genres = Some(vec![g]);
                        }
                        None => notes.push("είδος: δεν βρέθηκε".into()),
                    }
                } else {
                    notes.push("είδος: λείπουν καλλιτέχνης/τίτλος".into());
                }
            }
            match failed {
                Some(e) => {
                    stats.lock().unwrap().errors += 1;
                    ctx.log(format!("✘ {}: {e}", file_name(&t.path)));
                }
                None => match write_changes(&t.path, &ch) {
                    Ok(()) => {
                        stats.lock().unwrap().ok += 1;
                        if !ch.is_empty() {
                            journal.lock().unwrap().push(TagUndo { path: t.path.to_string_lossy().into(), old: t.snapshot(&ch) });
                        }
                        ctx.log(format!("✔ {}: {}", file_name(&t.path), notes.join(" · ")));
                    }
                    Err(e) => {
                        stats.lock().unwrap().errors += 1;
                        ctx.log(format!("✘ {}: {e}", file_name(&t.path)));
                    }
                },
            }
        }
        ctx.progress(done.fetch_add(1, Ordering::Relaxed) + 1, n);
    });
    journal_add("analysis", &journal.into_inner().unwrap());
    stats.into_inner().unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(f: f64, t: f64) -> f64 {
        [(1.0, 1.0), (2.0, 0.5), (3.0, 0.3), (4.0, 0.2)].iter().map(|(h, a)| a * (2.0 * std::f64::consts::PI * f * h * t).sin()).sum()
    }

    /// Συνθετικό κομμάτι: πρόοδος ακόρδων (I-IV-V-I) + kick σε κάθε beat.
    fn synth(root_pc: usize, minor: bool, bpm: f64, seconds: f64) -> Vec<f32> {
        let n = (SR as f64 * seconds) as usize;
        let mut y = vec![0.0f32; n];
        let base = 261.63 * 2f64.powf(root_pc as f64 / 12.0);
        let beat = 60.0 / bpm;
        let bar = beat * 4.0;
        let prog = [(0.0, minor), (5.0, minor), (7.0, false), (0.0, minor)];
        for (i, s) in y.iter_mut().enumerate() {
            let t = i as f64 / SR as f64;
            let (off, m) = prog[(t / bar) as usize % 4];
            let r = base * 2f64.powf(off / 12.0);
            let third = if m { 3.0 } else { 4.0 };
            let v: f64 = [r, r * 2f64.powf(third / 12.0), r * 2f64.powf(7.0 / 12.0)].iter().map(|f| tone(*f, t)).sum();
            let tb = t % beat;
            let kick = 0.9 * (2.0 * std::f64::consts::PI * (60.0 + 80.0 * (-tb * 40.0).exp()) * tb).sin() * (-tb * 25.0).exp();
            *s = (v * 0.12 + kick) as f32;
        }
        y
    }

    #[test]
    fn camelot_wheel() {
        assert_eq!(camelot(0, false), "8B");
        assert_eq!(camelot(9, true), "8A");
        assert_eq!(camelot(7, false), "9B");
        assert_eq!(camelot(5, false), "7B");
        assert_eq!(camelot(0, true), "5A");
        assert_eq!(camelot(6, true), "11A");
    }

    #[test]
    fn detects_key_and_bpm() {
        for (name, pc, minor, bpm) in [("C major", 0, false, 120.0), ("A minor", 9, true, 140.0), ("F# minor", 6, true, 100.0)] {
            let r = analyze_samples(&synth(pc, minor, bpm, 40.0)).unwrap();
            assert_eq!(r.key, camelot(pc, minor), "{name}: κλειδί {r:?}");
            assert!((r.bpm as f64 - bpm).abs() <= 2.0, "{name}: bpm {} αντί {bpm}", r.bpm);
            assert!((1..=10).contains(&r.energy));
        }
    }
}

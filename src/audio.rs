//! Αποκωδικοποίηση ήχου (symphonia) και απλή μείωση δειγματοληψίας.
use anyhow::{anyhow, Result};
use std::path::Path;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

pub struct Pcm {
    pub rate: u32,
    pub channels: usize,
    /// διαπλεκόμενα δείγματα f32 (−1…1)
    pub data: Vec<f32>,
}

impl Pcm {
    pub fn frames(&self) -> usize {
        if self.channels == 0 {
            0
        } else {
            self.data.len() / self.channels
        }
    }

    pub fn mono(&self) -> Vec<f32> {
        let ch = self.channels.max(1);
        self.data.chunks_exact(ch).map(|f| f.iter().sum::<f32>() / ch as f32).collect()
    }
}

/// Αποκωδικοποιεί το αρχείο. `start_s`/`max_s` περιορίζουν το παράθυρο (None = όλο το αρχείο).
pub fn decode(path: &Path, start_s: f64, max_s: Option<f64>) -> Result<Pcm> {
    let file = std::fs::File::open(path)?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(e) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(e);
    }
    let mut format = symphonia::default::get_probe()
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(|e| anyhow!("μη υποστηριζόμενη μορφή: {e}"))?;
    let track = format.default_track(TrackType::Audio).ok_or_else(|| anyhow!("δεν βρέθηκε ήχος"))?;
    let track_id = track.id;
    let params = track.codec_params.as_ref().and_then(|p| p.audio()).ok_or_else(|| anyhow!("άγνωστος κωδικοποιητής"))?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(|e| anyhow!("κωδικοποιητής: {e}"))?;

    let mut out = Pcm { rate: 0, channels: 0, data: Vec::new() };
    let mut tmp: Vec<f32> = Vec::new();
    let mut skipped_frames = 0usize;
    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(Error::ResetRequired) => break,
            Err(e) => return Err(anyhow!("{e}")),
        };
        if packet.track_id != track_id {
            continue;
        }
        let buf = match decoder.decode(&packet) {
            Ok(b) => b,
            Err(Error::DecodeError(_)) | Err(Error::IoError(_)) => continue,
            Err(e) => return Err(anyhow!("{e}")),
        };
        let spec = buf.spec();
        out.rate = spec.rate();
        out.channels = spec.channels().count();
        tmp.resize(buf.samples_interleaved(), 0.0);
        buf.copy_to_slice_interleaved(&mut tmp);
        let ch = out.channels.max(1);
        let start_frames = (start_s * out.rate as f64) as usize;
        let mut slice: &[f32] = &tmp;
        if skipped_frames < start_frames {
            let drop = (start_frames - skipped_frames).min(slice.len() / ch);
            skipped_frames += drop;
            slice = &slice[drop * ch..];
        }
        out.data.extend_from_slice(slice);
        if let Some(m) = max_s {
            if out.frames() as f64 >= m * out.rate as f64 {
                out.data.truncate((m * out.rate as f64) as usize * ch);
                break;
            }
        }
    }
    if out.rate == 0 || out.data.is_empty() {
        return Err(anyhow!("δεν αποκωδικοποιήθηκε ήχος"));
    }
    Ok(out)
}

/// Μείωση/αλλαγή δειγματοληψίας mono σήματος με μέσο όρο επιφάνειας (αρκεί για ανάλυση).
pub fn resample_avg(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to {
        return x.to_vec();
    }
    let ratio = from as f64 / to as f64;
    let n = (x.len() as f64 / ratio) as usize;
    (0..n)
        .map(|i| {
            let a = i as f64 * ratio;
            let b = ((i + 1) as f64 * ratio).min(x.len() as f64);
            let (ia, ib) = (a as usize, (b.ceil() as usize).min(x.len()));
            let mut sum = 0.0f64;
            for (k, v) in x[ia..ib].iter().enumerate() {
                let lo = (ia + k) as f64;
                let w = (lo + 1.0).min(b) - lo.max(a);
                sum += *v as f64 * w.max(0.0);
            }
            (sum / (b - a).max(1e-9)) as f32
        })
        .collect()
}

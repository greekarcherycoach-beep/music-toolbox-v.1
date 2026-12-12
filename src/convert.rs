//! Μετατροπή lossless → MP3 CBR 320 kbps (LAME), με διατήρηση tags και εξωφύλλου. Χωρίς ffmpeg.
use anyhow::{anyhow, Result};
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::tag::{TagExt, TagType};
use mp3lame_encoder::{Bitrate, Builder, DualPcm, FlushNoGap, MonoPcm, Quality};
use rayon::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use crate::audio::{decode, Pcm};
use crate::jobs::Ctx;
use crate::tags::{write_options, Track};
use crate::util::*;

const LAME_RATES: [u32; 9] = [8000, 11025, 12000, 16000, 22050, 24000, 32000, 44100, 48000];

#[derive(Clone, Debug)]
pub struct Options {
    pub out_dir: Option<PathBuf>,
    pub include_lossy: bool,
    pub move_originals: bool,
    pub workers: usize,
}

#[derive(Default, Clone, Debug)]
pub struct Stats {
    pub ok: usize,
    pub skipped: usize,
    pub errors: usize,
}

pub fn should_convert(t: &Track, include_lossy: bool) -> bool {
    t.ext != "mp3" && (t.lossless || include_lossy)
}

fn target_rate(rate: u32) -> u32 {
    if LAME_RATES.contains(&rate) {
        rate
    } else if rate % 48000 == 0 {
        48000
    } else if rate % 44100 == 0 {
        44100
    } else if rate % 32000 == 0 {
        32000
    } else {
        44100
    }
}

/// Μείωση δειγματοληψίας ενός καναλιού: FIR windowed-sinc για ακέραιο λόγο, αλλιώς γραμμική παρεμβολή.
fn resample_channel(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to {
        return x.to_vec();
    }
    if from % to == 0 {
        let m = (from / to) as usize;
        let taps = 32 * m + 1;
        let fc = 0.46 / m as f64;
        let mid = (taps / 2) as f64;
        let mut h: Vec<f32> = (0..taps)
            .map(|k| {
                let t = k as f64 - mid;
                let sinc = if t == 0.0 { 2.0 * fc } else { (2.0 * std::f64::consts::PI * fc * t).sin() / (std::f64::consts::PI * t) };
                let w = 0.42 - 0.5 * (2.0 * std::f64::consts::PI * k as f64 / (taps - 1) as f64).cos()
                    + 0.08 * (4.0 * std::f64::consts::PI * k as f64 / (taps - 1) as f64).cos();
                (sinc * w) as f32
            })
            .collect();
        let sum: f32 = h.iter().sum();
        h.iter_mut().for_each(|v| *v /= sum);
        let n = x.len() / m;
        let half = taps / 2;
        return (0..n)
            .map(|i| {
                let c = i * m;
                let (lo, hi) = (c.saturating_sub(half), (c + half + 1).min(x.len()));
                let off = half - (c - lo);
                x[lo..hi].iter().zip(&h[off..]).map(|(a, b)| a * b).sum()
            })
            .collect();
    }
    let ratio = from as f64 / to as f64;
    let n = (x.len() as f64 / ratio) as usize;
    (0..n)
        .map(|i| {
            let p = i as f64 * ratio;
            let k = p as usize;
            let f = (p - k as f64) as f32;
            let a = x[k.min(x.len() - 1)];
            let b = x[(k + 1).min(x.len() - 1)];
            a + (b - a) * f
        })
        .collect()
}

/// Αποκωδικοποιεί και επιστρέφει (δείγματα ανά κανάλι, ρυθμός). Πάνω από 2 κανάλια → στερεοφωνικό (L+R).
fn prepare(pcm: &Pcm) -> (Vec<Vec<f32>>, u32) {
    let ch = pcm.channels.max(1);
    let out_ch = ch.min(2);
    let mut chans: Vec<Vec<f32>> = vec![Vec::with_capacity(pcm.frames()); out_ch];
    for frame in pcm.data.chunks_exact(ch) {
        for (c, v) in chans.iter_mut().enumerate() {
            v.push(frame[c]);
        }
    }
    let to = target_rate(pcm.rate);
    let chans = chans.iter().map(|c| resample_channel(c, pcm.rate, to)).collect();
    (chans, to)
}

pub fn encode_mp3(pcm: &Pcm, bitrate_kbps: u32) -> Result<Vec<u8>> {
    let (chans, rate) = prepare(pcm);
    let mut b = Builder::new().ok_or_else(|| anyhow!("LAME: αδυναμία δημιουργίας"))?;
    let e = |m: &str| anyhow!("LAME: {m}");
    b.set_num_channels(chans.len() as u8).map_err(|_| e("κανάλια"))?;
    b.set_sample_rate(rate).map_err(|_| e("ρυθμός δειγματοληψίας"))?;
    b.set_brate(match bitrate_kbps {
        128 => Bitrate::Kbps128,
        192 => Bitrate::Kbps192,
        256 => Bitrate::Kbps256,
        _ => Bitrate::Kbps320,
    })
    .map_err(|_| e("bitrate"))?;
    b.set_quality(Quality::Best).map_err(|_| e("ποιότητα"))?;
    b.set_mode(if chans.len() == 2 { mp3lame_encoder::Mode::JointStereo } else { mp3lame_encoder::Mode::Mono }).map_err(|_| e("mode"))?;
    let mut enc = b.build().map_err(|_| e("build"))?;
    let n = chans[0].len();
    let mut out: Vec<u8> = Vec::with_capacity(mp3lame_encoder::max_required_buffer_size(n));
    // σε κομμάτια, για να μη ζητάμε τεράστιο buffer
    for start in (0..n).step_by(1 << 18) {
        let end = (start + (1 << 18)).min(n);
        out.reserve(mp3lame_encoder::max_required_buffer_size(end - start));
        let sz = if chans.len() == 2 {
            enc.encode(DualPcm { left: &chans[0][start..end], right: &chans[1][start..end] }, out.spare_capacity_mut())
        } else {
            enc.encode(MonoPcm(&chans[0][start..end]), out.spare_capacity_mut())
        }
        .map_err(|e| anyhow!("LAME encode: {e:?}"))?;
        unsafe { out.set_len(out.len() + sz) };
    }
    out.reserve(8192);
    let sz = enc.flush::<FlushNoGap>(out.spare_capacity_mut()).map_err(|e| anyhow!("LAME flush: {e:?}"))?;
    unsafe { out.set_len(out.len() + sz) };
    Ok(out)
}

/// Αντιγράφει tags + εξώφυλλο από το αρχικό στο MP3 (ID3v2.3).
fn copy_tags(src: &Path, dst: &Path) -> Result<()> {
    let tagged = lofty::read_from_path(src)?;
    if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
        let mut t = tag.clone();
        t.re_map(TagType::Id3v2);
        t.save_to_path(dst, write_options())?;
    }
    Ok(())
}

pub fn convert_one(t: &Track, dst: &Path, bitrate: u32) -> Result<()> {
    if let Some(p) = dst.parent() {
        std::fs::create_dir_all(p)?;
    }
    let tmp = dst.with_extension("part.mp3");
    let result = (|| -> Result<()> {
        let pcm = decode(&t.path, 0.0, None)?;
        let mp3 = encode_mp3(&pcm, bitrate)?;
        std::fs::write(&tmp, mp3)?;
        copy_tags(&t.path, &tmp)?;
        let dur = lofty::read_from_path(&tmp)?.properties().duration().as_secs_f64();
        let src_dur = pcm.frames() as f64 / pcm.rate as f64;
        if (dur - src_dur).abs() > 2.0 {
            return Err(anyhow!("διαφορά διάρκειας ({dur:.1}s αντί {src_dur:.1}s)"));
        }
        std::fs::rename(&tmp, dst)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

pub fn convert_library(tracks: &[Track], root: &Path, opts: &Options, ctx: &Ctx) -> Stats {
    let todo: Vec<(&Track, PathBuf)> = tracks
        .iter()
        .filter(|t| should_convert(t, opts.include_lossy))
        .map(|t| {
            let dst = match &opts.out_dir {
                Some(o) => o.join(t.path.strip_prefix(root).unwrap_or(&t.path)).with_extension("mp3"),
                None => t.path.with_extension("mp3"),
            };
            (t, dst)
        })
        .collect();
    let stats = Mutex::new(Stats::default());
    let journal: Mutex<Vec<MoveEntry>> = Mutex::new(Vec::new());
    let done = AtomicUsize::new(0);
    let pool = rayon::ThreadPoolBuilder::new().num_threads(opts.workers.max(1)).build().unwrap();
    pool.install(|| {
        todo.par_iter().for_each(|(t, dst)| {
            if ctx.cancelled() {
                return;
            }
            if dst.exists() {
                stats.lock().unwrap().skipped += 1;
                ctx.log(format!("↷ {}: υπάρχει ήδη το MP3", t.name()));
            } else {
                match convert_one(t, dst, 320) {
                    Ok(()) => {
                        stats.lock().unwrap().ok += 1;
                        ctx.log(format!("✔ {}", t.name()));
                        if opts.move_originals {
                            let od = unique_path(&root.join("_Originals").join(t.path.strip_prefix(root).unwrap_or(&t.path)));
                            if move_file(&t.path, &od).is_ok() {
                                journal
                                    .lock()
                                    .unwrap()
                                    .push(MoveEntry { old: t.path.to_string_lossy().into(), new: od.to_string_lossy().into() });
                            }
                        }
                    }
                    Err(e) => {
                        stats.lock().unwrap().errors += 1;
                        ctx.log(format!("✘ {}: {e}", t.name()));
                    }
                }
            }
            ctx.progress(done.fetch_add(1, Ordering::Relaxed) + 1, todo.len());
        });
    });
    journal_add("originals", &journal.into_inner().unwrap());
    stats.into_inner().unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav_bytes(rate: u32, secs: f64, freq: f64, amp: f64) -> Vec<u8> {
        let n = (rate as f64 * secs) as usize;
        let mut d = Vec::new();
        for i in 0..n {
            let v = (amp * 32767.0 * (2.0 * std::f64::consts::PI * freq * i as f64 / rate as f64).sin()) as i16;
            d.extend_from_slice(&v.to_le_bytes());
            d.extend_from_slice(&v.to_le_bytes());
        }
        let mut w = Vec::new();
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + d.len() as u32).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&2u16.to_le_bytes());
        w.extend_from_slice(&rate.to_le_bytes());
        w.extend_from_slice(&(rate * 4).to_le_bytes());
        w.extend_from_slice(&4u16.to_le_bytes());
        w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&(d.len() as u32).to_le_bytes());
        w.extend_from_slice(&d);
        w
    }

    fn rms(x: &[f32]) -> f64 {
        (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
    }

    #[test]
    fn wav_to_mp3_320_roundtrip_with_hires_resample() {
        let dir = std::env::temp_dir().join(format!("mt_conv_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for rate in [44100u32, 96000] {
            let src = dir.join(format!("t{rate}.wav"));
            std::fs::write(&src, wav_bytes(rate, 3.0, 440.0, 0.5)).unwrap();
            let t = crate::tags::read_track(&src);
            assert!(t.lossless);
            let dst = dir.join(format!("t{rate}.mp3"));
            convert_one(&t, &dst, 320).unwrap();
            let back = decode(&dst, 0.0, None).unwrap();
            let secs = back.frames() as f64 / back.rate as f64;
            assert!((secs - 3.0).abs() < 0.2, "διάρκεια {secs}");
            assert!(LAME_RATES.contains(&back.rate));
            // πλάτος: 0.5*sin => RMS ≈ 0.354 (αφήνουμε περιθώριο για την αρχή/τέλος)
            let m = back.mono();
            let r = rms(&m[m.len() / 4..m.len() * 3 / 4]);
            assert!((r - 0.354).abs() < 0.05, "RMS {r} (rate {rate})");
            let br = lofty::read_from_path(&dst).unwrap().properties().audio_bitrate().unwrap();
            assert!((315..=325).contains(&br), "bitrate {br}");
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}

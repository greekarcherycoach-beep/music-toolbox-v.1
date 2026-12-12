//! Online εμπλουτισμός μεταδεδομένων ανά άλμπουμ (Deezer / iTunes / MusicBrainz).
use std::collections::HashMap;
use std::path::PathBuf;

use crate::jobs::Ctx;
use crate::online::{find_candidates, merge_with_single, merge_with_track, search_single};
use crate::rename::{info_for, Info};
use crate::tags::Track;
use crate::util::norm;

pub fn online_enrich(tracks: &[Track], min_score: f64, ctx: &Ctx) -> HashMap<PathBuf, Info> {
    let mut result: HashMap<PathBuf, Info> = HashMap::new();
    let mut groups: HashMap<(PathBuf, String), Vec<(&Track, Info)>> = HashMap::new();
    let mut loose: Vec<(&Track, Info)> = Vec::new();
    for t in tracks {
        let info = info_for(t);
        if !info.album.is_empty() {
            groups.entry((t.dir(), norm(&info.album))).or_default().push((t, info));
        } else if !info.title.is_empty() {
            loose.push((t, info));
        }
    }
    let total = groups.len() + loose.len();
    let mut n = 0;
    for items in groups.values() {
        if ctx.cancelled() {
            break;
        }
        n += 1;
        let most = |f: &dyn Fn(&Info) -> String| -> String {
            let mut c: HashMap<String, usize> = HashMap::new();
            for (_, i) in items {
                *c.entry(f(i)).or_default() += 1;
            }
            c.into_iter().max_by_key(|x| x.1).map(|x| x.0).unwrap_or_default()
        };
        let album = most(&|i| i.album.clone());
        let artist = most(&|i| i.artist.clone());
        let titles: Vec<String> = items.iter().map(|(_, i)| i.title.clone()).collect();
        let (cands, errs) = find_candidates(&album, &artist, &titles);
        match cands.first().filter(|c| c.score >= min_score) {
            Some(c) => {
                for (pos, (t, info)) in items.iter().enumerate() {
                    if let Some(j) = c.matched.get(&pos) {
                        result.insert(t.path.clone(), merge_with_track(info, &c.tracks[*j], &c.title, &c.artist, &c.year));
                    }
                }
                ctx.log(format!("🌐 {album}: {} «{}» ({}/{})", c.source, c.title, c.matched.len(), titles.len()));
            }
            None => ctx.log(format!(
                "? {album}: δεν βρέθηκε αξιόπιστο ταίριασμα{}",
                if errs.is_empty() { String::new() } else { format!(" ({})", errs.join("; ")) }
            )),
        }
        ctx.progress(n, total);
    }
    for (t, info) in &loose {
        if ctx.cancelled() {
            break;
        }
        n += 1;
        if let Some(r) = search_single(&info.title, &info.artist) {
            result.insert(t.path.clone(), merge_with_single(info, &r));
        }
        ctx.progress(n, total);
    }
    result
}

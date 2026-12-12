//! Ενοποίηση ειδών: πεζά/κεφαλαία, συνώνυμα, παρόμοια ονόματα.
use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

use crate::jobs::Ctx;
use crate::tags::{write_changes, TagChanges, TagUndo, Track};
use crate::util::{file_name, journal_add};

static ALIASES: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| {
    let pairs: &[(&[&str], &str)] = &[
        (&["hiphop", "hiphoprap", "rap", "rapandhiphop"], "Hip-Hop"),
        (&["rnb", "randb", "rhythmandblues", "rnbsoul", "soulrnb"], "R&B"),
        (&["electronica", "electronicmusic", "edm", "electronic"], "Electronic"),
        (&["dnb", "drumnbass", "drumandbass"], "Drum & Bass"),
        (&["altrock", "alternativerock"], "Alternative Rock"),
        (&["popmusic"], "Pop"),
        (&["rockmusic"], "Rock"),
        (&["rocknroll", "rockandroll"], "Rock & Roll"),
        (&["classicalmusic", "classic"], "Classical"),
        (&["ost", "soundtracks", "soundtrack", "filmscore", "score"], "Soundtrack"),
        (&["worldmusic", "world"], "World"),
        (&["folkmusic"], "Folk"),
        (&["greek", "ελληνικα", "ελληνικη", "ελληνικο", "ελληνικημουσικη", "ελληνικά", "ελληνική", "ελληνικό", "ελληνικήμουσική"], "Greek"),
        (&["heavymetal"], "Heavy Metal"),
        (&["hardrock"], "Hard Rock"),
        (&["punkrock"], "Punk Rock"),
        (&["indierock"], "Indie Rock"),
        (&["indiepop"], "Indie Pop"),
        (&["synthpop"], "Synth-Pop"),
    ];
    pairs.iter().flat_map(|(ks, v)| ks.iter().map(move |k| (*k, *v))).collect()
});

pub fn gkey(s: &str) -> String {
    s.to_lowercase().replace('&', "and").chars().filter(|c| c.is_alphanumeric()).collect()
}

pub fn smart_case(s: &str) -> String {
    let all_lower = s == s.to_lowercase();
    let all_upper = s == s.to_uppercase();
    if !(all_lower || all_upper) || (all_upper && s.chars().count() <= 3) {
        return s.to_string();
    }
    let mut out = String::new();
    let mut new_word = true;
    for c in s.chars() {
        if c.is_alphabetic() {
            if new_word {
                out.extend(c.to_uppercase());
            } else {
                out.extend(c.to_lowercase());
            }
            new_word = false;
        } else {
            out.push(c);
            new_word = true;
        }
    }
    out
}

#[derive(Clone, Debug)]
pub struct GenreRow {
    pub orig: String,
    pub count: usize,
    pub target: String,
    pub reason: String,
}

pub fn plan_genres(tracks: &[Track]) -> Vec<GenreRow> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for t in tracks {
        let mut seen = std::collections::HashSet::new();
        for g in &t.genres {
            if seen.insert(g) {
                *counts.entry(g.clone()).or_default() += 1;
            }
        }
    }
    // κλειδί -> παραλλαγές
    let mut by_key: BTreeMap<String, Vec<(String, usize)>> = BTreeMap::new();
    for (g, c) in &counts {
        by_key.entry(gkey(g)).or_default().push((g.clone(), *c));
    }
    let mut canon: BTreeMap<String, (String, usize)> = BTreeMap::new(); // key -> (όνομα, σύνολο)
    for (k, vs) in &by_key {
        let best = vs.iter().max_by_key(|(g, c)| (*c, *g != g.to_lowercase() && *g != g.to_uppercase())).unwrap();
        let name = ALIASES.get(k.as_str()).map(|s| s.to_string()).unwrap_or_else(|| smart_case(&best.0));
        canon.insert(k.clone(), (name, vs.iter().map(|(_, c)| c).sum()));
    }
    // ίδιο κανονικό όνομα => ένα κλειδί (νικά το πιο συχνό)
    let mut order: Vec<&String> = canon.keys().collect();
    order.sort_by_key(|k| std::cmp::Reverse(canon[*k].1));
    let mut final_name: BTreeMap<String, String> = BTreeMap::new();
    let mut final_total: BTreeMap<String, usize> = BTreeMap::new();
    for k in &order {
        let (name, total) = &canon[*k];
        let ck = gkey(name);
        final_name.entry(ck.clone()).or_insert_with(|| name.clone());
        *final_total.entry(ck).or_default() += total;
    }
    // ασαφής ένωση παρόμοιων (π.χ. «Alternativ Rock» -> «Alternative Rock»)
    let mut keys: Vec<&String> = final_name.keys().collect();
    keys.sort_by_key(|k| std::cmp::Reverse(final_total[*k]));
    let mut roots: Vec<String> = Vec::new();
    let mut resolve: BTreeMap<String, String> = BTreeMap::new();
    for ck in keys {
        let hit = if ck.chars().count() >= 5 {
            roots.iter().find(|r| r.chars().count() >= 5 && strsim::normalized_levenshtein(ck, r) >= 0.9).cloned()
        } else {
            None
        };
        match hit {
            Some(r) => {
                resolve.insert(ck.clone(), r);
            }
            None => {
                roots.push(ck.clone());
                resolve.insert(ck.clone(), ck.clone());
            }
        }
    }
    let mut rows: Vec<GenreRow> = counts
        .iter()
        .map(|(g, c)| {
            let ck = gkey(&canon[&gkey(g)].0);
            let target = final_name[&resolve[&ck]].clone();
            let reason = if *g == target {
                "—"
            } else if gkey(g) == gkey(&target) {
                "πεζά/κεφαλαία/σύμβολα"
            } else if ALIASES.contains_key(gkey(g).as_str()) {
                "συνώνυμο"
            } else {
                "παρόμοιο"
            };
            GenreRow { orig: g.clone(), count: *c, target, reason: reason.into() }
        })
        .collect();
    rows.sort_by(|a, b| (a.target.to_lowercase(), std::cmp::Reverse(a.count)).cmp(&(b.target.to_lowercase(), std::cmp::Reverse(b.count))));
    rows
}

pub fn apply_genres(tracks: &[Track], mapping: &HashMap<String, String>, first_only: bool, ctx: &Ctx) -> (usize, usize) {
    let mut todo: Vec<(&Track, Vec<String>)> = Vec::new();
    for t in tracks.iter().filter(|t| !t.genres.is_empty()) {
        let mut new: Vec<String> = Vec::new();
        for g in &t.genres {
            let m = mapping.get(g).cloned().unwrap_or_else(|| g.clone());
            if !m.is_empty() && !new.contains(&m) {
                new.push(m);
            }
        }
        if first_only {
            new.truncate(1);
        }
        if new != t.genres {
            todo.push((t, new));
        }
    }
    let (mut ok, mut bad) = (0, 0);
    let mut journal = Vec::new();
    for (i, (t, new)) in todo.iter().enumerate() {
        if ctx.cancelled() {
            break;
        }
        let ch = TagChanges { genres: Some(new.clone()), ..Default::default() };
        match write_changes(&t.path, &ch) {
            Ok(()) => {
                ok += 1;
                journal.push(TagUndo { path: t.path.to_string_lossy().into(), old: t.snapshot(&ch) });
            }
            Err(e) => {
                bad += 1;
                ctx.log(format!("✘ {}: {e}", file_name(&t.path)));
            }
        }
        ctx.progress(i + 1, todo.len());
    }
    journal_add("genres", &journal);
    (ok, bad)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tr(g: &[&str]) -> Track {
        Track { genres: g.iter().map(|s| s.to_string()).collect(), ..Default::default() }
    }

    #[test]
    fn merges_synonyms_case_and_similar() {
        let tracks = vec![
            tr(&["hip hop"]),
            tr(&["Hip-Hop"]),
            tr(&["RAP"]),
            tr(&["rock"]),
            tr(&["Rock"]),
            tr(&["Rock"]),
            tr(&["Alternative Rock"]),
            tr(&["Alternativ Rock"]),
            tr(&["Jazz"]),
        ];
        let rows = plan_genres(&tracks);
        let m: HashMap<_, _> = rows.iter().map(|r| (r.orig.as_str(), r.target.as_str())).collect();
        assert_eq!(m["hip hop"], "Hip-Hop");
        assert_eq!(m["RAP"], "Hip-Hop");
        assert_eq!(m["rock"], "Rock");
        assert_eq!(m["Alternativ Rock"], "Alternative Rock");
        assert_eq!(m["Jazz"], "Jazz");
    }

    #[test]
    fn smart_case_works() {
        assert_eq!(smart_case("drum and bass"), "Drum And Bass");
        assert_eq!(smart_case("R&B"), "R&B");
        assert_eq!(smart_case("RnB"), "RnB");
        assert_eq!(smart_case("POP ROCK"), "Pop Rock");
    }
}

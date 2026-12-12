//! Online πηγές: Deezer, iTunes, MusicBrainz (+ Cover Art Archive). Μόνο δημόσια APIs, χωρίς κλειδιά.
use anyhow::{anyhow, Result};
use regex::Regex;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use crate::rename::Info;
use crate::util::{norm, similar};

const UA: &str = "MusicToolbox/0.1 (personal tool; https://github.com/)";

static AGENT: LazyLock<ureq::Agent> =
    LazyLock::new(|| ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(25))).user_agent(UA).build().into());

static LAST: LazyLock<Mutex<HashMap<&'static str, Instant>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// Σεβόμαστε τα όρια των υπηρεσιών: ελάχιστο διάστημα ανά υπηρεσία.
fn throttle(service: &'static str, gap_ms: u64) {
    let wait = {
        let mut m = LAST.lock().unwrap();
        let now = Instant::now();
        let next = m.get(service).map(|t| *t + Duration::from_millis(gap_ms)).unwrap_or(now);
        let start = next.max(now);
        m.insert(service, start);
        start.saturating_duration_since(now)
    };
    if !wait.is_zero() {
        std::thread::sleep(wait);
    }
}

fn get_json(service: &'static str, gap_ms: u64, base: &str, params: &[(&str, &str)]) -> Result<Value> {
    for attempt in 0..3u64 {
        throttle(service, gap_ms);
        let mut req = AGENT.get(base).header("Accept", "application/json");
        for (k, v) in params {
            req = req.query(*k, *v);
        }
        match req.call() {
            Ok(mut resp) => return Ok(resp.body_mut().read_json::<Value>()?),
            Err(ureq::Error::StatusCode(c)) if (c == 429 || c == 503) && attempt < 2 => {
                std::thread::sleep(Duration::from_secs(2 + attempt * 2));
            }
            Err(e) => return Err(anyhow!("{service}: {e}")),
        }
    }
    Err(anyhow!("{service}: ο server δεν απάντησε"))
}

pub fn get_bytes(service: &'static str, gap_ms: u64, url: &str) -> Result<Vec<u8>> {
    throttle(service, gap_ms);
    let mut resp = AGENT.get(url).call().map_err(|e| anyhow!("{service}: {e}"))?;
    Ok(resp.body_mut().with_config().limit(25 * 1024 * 1024).read_to_vec()?)
}

fn deezer(path: &str, params: &[(&str, &str)]) -> Result<Value> {
    get_json("deezer", 250, &format!("https://api.deezer.com/{path}"), params)
}
fn itunes(path: &str, params: &[(&str, &str)]) -> Result<Value> {
    get_json("itunes", 1500, &format!("https://itunes.apple.com/{path}"), params)
}
fn mb(path: &str, params: &[(&str, &str)]) -> Result<Value> {
    let mut p = params.to_vec();
    p.push(("fmt", "json"));
    get_json("mb", 1150, &format!("https://musicbrainz.org/ws/2/{path}"), &p)
}

fn s<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("")
}
fn arr<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key).and_then(|x| x.as_array()).map(|a| a.as_slice()).unwrap_or(&[])
}
fn num(v: &Value, key: &str) -> u32 {
    v.get(key).and_then(|x| x.as_u64()).unwrap_or(0) as u32
}

// ------------------------------------------------------------------ βοηθητικά ταιριάσματος
static BRACKETS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[[^\]]*\]").unwrap());
static DISC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)[\(\[]?\b(?:cd|disc|disk)\s*\d+\b[\)\]]?").unwrap());
static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\w+").unwrap());
static WS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());

pub fn clean_album(album: &str) -> String {
    let a = BRACKETS.replace_all(&album.replace('_', " "), " ").into_owned();
    let a = DISC.replace_all(&a, " ");
    WS.replace_all(&a, " ").trim().to_string()
}

fn album_keywords(album: &str) -> Vec<String> {
    let mut w: Vec<String> =
        WORD.find_iter(&clean_album(album)).map(|m| m.as_str().to_string()).filter(|w| w.chars().count() >= 3).collect();
    w.sort_by_key(|x| std::cmp::Reverse(x.chars().count()));
    w.truncate(5);
    w
}

fn sample_titles(titles: &[String]) -> Vec<String> {
    let set: BTreeSet<&String> = titles.iter().filter(|t| norm(t).chars().count() >= 5).collect();
    let mut v: Vec<String> = set.into_iter().cloned().collect();
    v.sort_by_key(|t| std::cmp::Reverse(t.chars().count()));
    v.truncate(4);
    v
}

pub fn is_various(artist: &str) -> bool {
    let n = norm(artist);
    n.is_empty() || n == "variousartists" || n == "various" || n == "va"
}

fn lucene_escape(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        if "+-&|!(){}[]^\"~*?:\\/".contains(c) {
            o.push('\\');
        }
        o.push(c);
    }
    o
}

fn credit_name(v: &Value) -> String {
    v.as_array().map(|a| a.iter().map(|c| format!("{}{}", s(c, "name"), s(c, "joinphrase"))).collect::<String>()).unwrap_or_default()
}

// ------------------------------------------------------------------ υποψήφιες κυκλοφορίες
#[derive(Clone, Debug, Default)]
pub struct RTrack {
    pub title: String,
    pub artist: String,
    pub disc: u32,
    pub position: u32,
}

#[derive(Clone, Debug)]
pub struct Candidate {
    pub source: &'static str,
    pub id: String,
    pub title: String,
    pub artist: String,
    pub year: String,
    pub tracks: Vec<RTrack>,
    /// θέση τοπικού αρχείου -> θέση κομματιού κυκλοφορίας
    pub matched: HashMap<usize, usize>,
    pub score: f64,
}

/// Ένα-προς-ένα ταίριασμα τίτλων αρχείων με κομμάτια κυκλοφορίας.
pub fn match_tracks(local: &[String], tracks: &[RTrack], threshold: f64) -> HashMap<usize, usize> {
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for (i, lt) in local.iter().enumerate() {
        for (j, t) in tracks.iter().enumerate() {
            let sc = similar(lt, &t.title);
            if sc >= threshold {
                pairs.push((sc, i, j));
            }
        }
    }
    pairs.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (mut ui, mut uj, mut res) = (BTreeSet::new(), BTreeSet::new(), HashMap::new());
    for (_, i, j) in pairs {
        if ui.contains(&i) || uj.contains(&j) {
            continue;
        }
        res.insert(i, j);
        ui.insert(i);
        uj.insert(j);
    }
    res
}

fn candidate(
    source: &'static str,
    id: String,
    title: String,
    artist: String,
    year: String,
    tracks: Vec<RTrack>,
    titles: &[String],
) -> Candidate {
    let matched = match_tracks(titles, &tracks, 0.78);
    let score = matched.len() as f64 / titles.len().max(1) as f64;
    Candidate { source, id, title, artist, year, tracks, matched, score }
}

fn mb_candidate(rid: &str, titles: &[String]) -> Result<Candidate> {
    let full = mb(&format!("release/{rid}"), &[("inc", "recordings+artist-credits")])?;
    let mut tracks = Vec::new();
    for medium in arr(&full, "media") {
        for t in arr(medium, "tracks") {
            tracks.push(RTrack {
                title: s(t, "title").into(),
                artist: credit_name(t.get("artist-credit").unwrap_or(&Value::Null)),
                disc: num(medium, "position"),
                position: t.get("position").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
            });
        }
    }
    Ok(candidate(
        "MusicBrainz",
        rid.into(),
        s(&full, "title").into(),
        credit_name(full.get("artist-credit").unwrap_or(&Value::Null)),
        s(&full, "date").chars().take(4).collect(),
        tracks,
        titles,
    ))
}

fn mb_by_name(album: &str, artist: &str, titles: &[String]) -> Result<Vec<Candidate>> {
    let clean = clean_album(album);
    let kws = album_keywords(album);
    let mut queries = Vec::new();
    if !is_various(artist) {
        queries.push(format!("release:\"{}\" AND artist:\"{}\"", lucene_escape(&clean), lucene_escape(artist)));
    }
    queries.push(format!("release:\"{}\"", lucene_escape(&clean)));
    if !kws.is_empty() {
        queries.push(format!("release:({})", kws.iter().map(|w| lucene_escape(w)).collect::<Vec<_>>().join(" AND ")));
    }
    let mut ids: Vec<String> = Vec::new();
    for q in queries {
        for r in arr(&mb("release", &[("query", &q), ("limit", "4")])?, "releases") {
            let id = s(r, "id").to_string();
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        if ids.len() >= 3 {
            break;
        }
    }
    ids.iter().take(4).map(|i| mb_candidate(i, titles)).collect()
}

fn mb_by_tracks(titles: &[String]) -> Result<Vec<Candidate>> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for t in sample_titles(titles) {
        let q = format!("recording:\"{}\"", lucene_escape(&t));
        for rec in arr(&mb("recording", &[("query", &q), ("limit", "20")])?, "recordings") {
            if similar(&t, s(rec, "title")) < 0.85 {
                continue;
            }
            for rel in arr(rec, "releases") {
                *counts.entry(s(rel, "id").to_string()).or_default() += 1;
            }
        }
    }
    let mut v: Vec<_> = counts.into_iter().collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1));
    v.iter().take(3).map(|(i, _)| mb_candidate(i, titles)).collect()
}

fn deezer_candidate(aid: &str, titles: &[String]) -> Result<Candidate> {
    let info = deezer(&format!("album/{aid}"), &[])?;
    let data = deezer(&format!("album/{aid}/tracks"), &[("limit", "200")])?;
    let tracks = arr(&data, "data")
        .iter()
        .enumerate()
        .map(|(n, t)| RTrack {
            title: s(t, "title").into(),
            artist: t.get("artist").map(|a| s(a, "name").to_string()).unwrap_or_default(),
            disc: num(t, "disk_number"),
            position: match num(t, "track_position") {
                0 => n as u32 + 1,
                p => p,
            },
        })
        .collect();
    Ok(candidate(
        "Deezer",
        aid.into(),
        s(&info, "title").into(),
        info.get("artist").map(|a| s(a, "name").to_string()).unwrap_or_default(),
        s(&info, "release_date").chars().take(4).collect(),
        tracks,
        titles,
    ))
}

fn deezer_by_name(album: &str, titles: &[String]) -> Result<Vec<Candidate>> {
    let clean = clean_album(album);
    let kws = album_keywords(album);
    let mut queries = vec![format!("album:\"{}\"", clean.replace('"', " "))];
    if !kws.is_empty() {
        queries.push(kws.join(" "));
    }
    let mut ranked: Vec<(String, f64)> = Vec::new();
    for q in queries {
        for a in arr(&deezer("search/album", &[("q", &q), ("limit", "10")])?, "data") {
            let id = a.get("id").map(|x| x.to_string()).unwrap_or_default();
            if !ranked.iter().any(|(i, _)| *i == id) {
                ranked.push((id, similar(&clean, s(a, "title"))));
            }
        }
        if ranked.len() >= 3 {
            break;
        }
    }
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    ranked.iter().take(4).map(|(i, _)| deezer_candidate(i, titles)).collect()
}

fn deezer_by_tracks(titles: &[String]) -> Result<Vec<Candidate>> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for t in sample_titles(titles) {
        let q = format!("track:\"{}\"", t.replace('"', " "));
        for tr in arr(&deezer("search/track", &[("q", &q), ("limit", "25")])?, "data") {
            if let Some(al) = tr.get("album") {
                if similar(&t, s(tr, "title")) >= 0.85 {
                    *counts.entry(al.get("id").map(|x| x.to_string()).unwrap_or_default()).or_default() += 1;
                }
            }
        }
    }
    let mut v: Vec<_> = counts.into_iter().collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1));
    v.iter().take(3).map(|(i, _)| deezer_candidate(i, titles)).collect()
}

fn itunes_by_name(album: &str, artist: &str, titles: &[String]) -> Result<Vec<Candidate>> {
    let clean = clean_album(album);
    let term = if is_various(artist) { clean.clone() } else { format!("{clean} {artist}") };
    let data = itunes("search", &[("term", &term), ("entity", "album"), ("limit", "10")])?;
    let mut res: Vec<&Value> = arr(&data, "results").iter().collect();
    res.sort_by(|a, b| similar(&clean, s(b, "collectionName")).total_cmp(&similar(&clean, s(a, "collectionName"))));
    let mut out = Vec::new();
    for a in res.into_iter().take(3) {
        let id = a.get("collectionId").map(|x| x.to_string()).unwrap_or_default();
        let look = itunes("lookup", &[("id", &id), ("entity", "song")])?;
        let tracks = arr(&look, "results")
            .iter()
            .filter(|r| s(r, "wrapperType") == "track")
            .map(|r| RTrack {
                title: s(r, "trackName").into(),
                artist: s(r, "artistName").into(),
                disc: num(r, "discNumber"),
                position: num(r, "trackNumber"),
            })
            .collect();
        out.push(candidate(
            "iTunes",
            id,
            s(a, "collectionName").into(),
            s(a, "artistName").into(),
            s(a, "releaseDate").chars().take(4).collect(),
            tracks,
            titles,
        ));
    }
    Ok(out)
}

/// Δοκιμάζει όλες τις πηγές. Επιστρέφει (υποψήφιες, σφάλματα).
pub fn find_candidates(album: &str, artist: &str, titles: &[String]) -> (Vec<Candidate>, Vec<String>) {
    let mut cands: Vec<Candidate> = Vec::new();
    let mut errs: Vec<String> = Vec::new();
    fn run(label: &str, r: Result<Vec<Candidate>>, cands: &mut Vec<Candidate>, errs: &mut Vec<String>) {
        match r {
            Ok(v) => cands.extend(v),
            Err(e) => errs.push(format!("{label}: {}", e.to_string().chars().take(80).collect::<String>())),
        }
    }
    run("Deezer", deezer_by_name(album, titles), &mut cands, &mut errs);
    run("iTunes", itunes_by_name(album, artist, titles), &mut cands, &mut errs);
    run("MusicBrainz", mb_by_name(album, artist, titles), &mut cands, &mut errs);
    if cands.iter().map(|c| c.score).fold(0.0, f64::max) < 0.6 {
        run("Deezer (κομμάτια)", deezer_by_tracks(titles), &mut cands, &mut errs);
        run("MusicBrainz (κομμάτια)", mb_by_tracks(titles), &mut cands, &mut errs);
    }
    let mut seen = BTreeSet::new();
    cands.retain(|c| seen.insert((c.source, c.id.clone())));
    cands.sort_by(|a, b| {
        let ka = ((a.score * 100.0).round() as i64, -(a.tracks.len() as i64 - titles.len() as i64).abs());
        let kb = ((b.score * 100.0).round() as i64, -(b.tracks.len() as i64 - titles.len() as i64).abs());
        kb.cmp(&ka)
    });
    cands.truncate(12);
    (cands, errs)
}

#[derive(Clone, Debug, Default)]
pub struct Single {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub year: String,
}

/// Για αρχεία χωρίς άλμπουμ: Deezer πρώτα, μετά MusicBrainz.
pub fn search_single(title: &str, artist: &str) -> Option<Single> {
    let mut q = format!("track:\"{}\"", title.replace('"', " "));
    if !is_various(artist) {
        q += &format!(" artist:\"{}\"", artist.replace('"', " "));
    }
    if let Ok(d) = deezer("search/track", &[("q", &q), ("limit", "5")]) {
        let best = arr(&d, "data").iter().map(|t| (similar(title, s(t, "title")), t)).max_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((sc, t)) = best {
            if sc >= 0.85 {
                return Some(Single {
                    title: s(t, "title").into(),
                    artist: t.get("artist").map(|a| s(a, "name").to_string()).unwrap_or_default(),
                    album: t.get("album").map(|a| s(a, "title").to_string()).unwrap_or_default(),
                    year: String::new(),
                });
            }
        }
    }
    let mut q = format!("recording:\"{}\"", lucene_escape(title));
    if !is_various(artist) {
        q += &format!(" AND artist:\"{}\"", lucene_escape(artist));
    }
    let d = mb("recording", &[("query", &q), ("limit", "3")]).ok()?;
    let (sc, r) = arr(&d, "recordings").iter().map(|r| (similar(title, s(r, "title")), r)).max_by(|a, b| a.0.total_cmp(&b.0))?;
    if sc < 0.85 {
        return None;
    }
    let rel = arr(r, "releases").first();
    Some(Single {
        title: s(r, "title").into(),
        artist: credit_name(r.get("artist-credit").unwrap_or(&Value::Null)),
        album: rel.map(|x| s(x, "title").to_string()).unwrap_or_default(),
        year: rel.map(|x| s(x, "date").chars().take(4).collect()).unwrap_or_default(),
    })
}

pub fn merge_with_track(info: &Info, r: &RTrack, album: &str, albumartist: &str, year: &str) -> Info {
    let mut n = info.clone();
    if !r.title.is_empty() {
        n.title = r.title.clone();
    }
    if !r.artist.is_empty() {
        n.artist = r.artist.clone();
    }
    if !album.is_empty() {
        n.album = album.into();
    }
    if !albumartist.is_empty() {
        n.albumartist = albumartist.into();
    }
    if !year.is_empty() {
        n.year = year.into();
    }
    if r.position > 0 && n.track.is_empty() {
        n.track = r.position.to_string();
    }
    if r.disc > 0 && n.disc.is_empty() {
        n.disc = r.disc.to_string();
    }
    n.from_filename.clear();
    n.online = true;
    n
}

pub fn merge_with_single(info: &Info, r: &Single) -> Info {
    let mut n = info.clone();
    if !r.title.is_empty() {
        n.title = r.title.clone();
    }
    if !r.artist.is_empty() {
        n.artist = r.artist.clone();
    }
    if !r.album.is_empty() {
        n.album = r.album.clone();
    }
    if !r.year.is_empty() {
        n.year = r.year.clone();
    }
    n.from_filename.clear();
    n.online = true;
    n
}

// ------------------------------------------------------------------ είδος (genre)
/// Είδος κομματιού από iTunes (primaryGenreName), αλλιώς από το άλμπουμ στο Deezer.
pub fn genre_for(artist: &str, title: &str) -> Option<String> {
    let term = format!("{artist} {title}");
    if let Ok(d) = itunes("search", &[("term", &term), ("media", "music"), ("entity", "song"), ("limit", "5")]) {
        let best = arr(&d, "results")
            .iter()
            .map(|r| (similar(title, s(r, "trackName")).min(1.0) * 0.6 + similar(artist, s(r, "artistName")) * 0.4, r))
            .max_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((sc, r)) = best {
            let g = s(r, "primaryGenreName");
            if sc >= 0.8 && !g.is_empty() {
                return Some(g.to_string());
            }
        }
    }
    let q = format!("artist:\"{}\" track:\"{}\"", artist.replace('"', " "), title.replace('"', " "));
    let d = deezer("search/track", &[("q", &q), ("limit", "3")]).ok()?;
    let aid = arr(&d, "data").iter().find(|t| similar(title, s(t, "title")) >= 0.85)?.get("album")?.get("id")?.to_string();
    let al = deezer(&format!("album/{aid}"), &[]).ok()?;
    al.get("genres")?.get("data")?.as_array()?.first().map(|g| s(g, "name").to_string()).filter(|g| !g.is_empty())
}

// ------------------------------------------------------------------ εξώφυλλα
fn best_by<'a>(artist: &str, name: &str, items: impl Iterator<Item = (&'a str, &'a str, &'a Value)>) -> Option<&'a Value> {
    items
        .map(|(a, n, v)| ((similar(name, n) * 0.7 + if artist.is_empty() { 0.3 } else { similar(artist, a) * 0.3 }), v))
        .filter(|(sc, _)| *sc >= 0.75)
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, v)| v)
}

/// Εξώφυλλο από Deezer → iTunes → MusicBrainz/CAA. Επιστρέφει raw bytes εικόνας.
pub fn find_cover(artist: &str, album: &str, title: &str, ctx_log: &dyn Fn(String)) -> Option<Vec<u8>> {
    let album = clean_album(album);
    let by_album = !album.is_empty();
    let name = if by_album { album.as_str() } else { title };
    if name.is_empty() {
        return None;
    }
    // Deezer
    let r: Result<Option<Vec<u8>>> = (|| {
        let (path, q) = if by_album {
            ("search/album", format!("artist:\"{}\" album:\"{}\"", artist.replace('"', " "), name.replace('"', " ")))
        } else {
            ("search/track", format!("artist:\"{}\" track:\"{}\"", artist.replace('"', " "), name.replace('"', " ")))
        };
        let d = deezer(path, &[("q", &q), ("limit", "5")])?;
        let items = arr(&d, "data");
        let best = best_by(artist, name, items.iter().map(|v| (v.get("artist").map(|a| s(a, "name")).unwrap_or(""), s(v, "title"), v)));
        let holder = best.and_then(|b| if by_album { Some(b) } else { b.get("album") });
        let url = holder.map(|h| if !s(h, "cover_xl").is_empty() { s(h, "cover_xl") } else { s(h, "cover_big") }).filter(|u| !u.is_empty());
        url.map(|u| get_bytes("deezer", 250, u)).transpose()
    })();
    match r {
        Ok(Some(b)) => return Some(b),
        Ok(None) => {}
        Err(e) => ctx_log(format!("Deezer cover: {e}")),
    }
    // iTunes
    let r: Result<Option<Vec<u8>>> = (|| {
        let term = format!("{artist} {name}");
        let entity = if by_album { "album" } else { "song" };
        let d = itunes("search", &[("term", &term), ("media", "music"), ("entity", entity), ("limit", "5")])?;
        let key = if by_album { "collectionName" } else { "trackName" };
        let best = best_by(artist, name, arr(&d, "results").iter().map(|v| (s(v, "artistName"), s(v, key), v)));
        let url = best.map(|b| s(b, "artworkUrl100").replace("100x100bb", "1400x1400bb")).filter(|u| !u.is_empty());
        url.map(|u| get_bytes("itunes", 1500, &u)).transpose()
    })();
    match r {
        Ok(Some(b)) => return Some(b),
        Ok(None) => {}
        Err(e) => ctx_log(format!("iTunes cover: {e}")),
    }
    // MusicBrainz + Cover Art Archive (μόνο για άλμπουμ)
    if by_album {
        let r: Result<Option<Vec<u8>>> = (|| {
            let q = format!("releasegroup:\"{}\" AND artist:\"{}\"", lucene_escape(name), artist.replace('"', " "));
            let d = mb("release-group", &[("query", &q), ("limit", "5")])?;
            let groups = arr(&d, "release-groups");
            let best = best_by(
                artist,
                name,
                groups
                    .iter()
                    .map(|g| (g.get("artist-credit").and_then(|a| a.get(0)).map(|c| s(c, "name")).unwrap_or(""), s(g, "title"), g)),
            );
            if let Some(b) = best {
                for size in ["front-1200", "front-500", "front"] {
                    let url = format!("https://coverartarchive.org/release-group/{}/{size}", s(b, "id"));
                    if let Ok(bytes) = get_bytes("caa", 1000, &url) {
                        return Ok(Some(bytes));
                    }
                }
            }
            Ok(None)
        })();
        match r {
            Ok(Some(b)) => return Some(b),
            Ok(None) => {}
            Err(e) => ctx_log(format!("MusicBrainz cover: {e}")),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn album_cleaning_and_matching() {
        assert_eq!(clean_album("Soulsville U.S.A._ A Celebration Of Stax [CD1]"), "Soulsville U.S.A. A Celebration Of Stax");
        assert!(is_various("Various Artists") && !is_various("Queen"));
        let local = vec!["Lonely Road".to_string(), "Other Road".to_string(), "Nothing".to_string()];
        let remote = vec![
            RTrack { title: "Other Road".into(), position: 2, ..Default::default() },
            RTrack { title: "Lonely Road".into(), position: 1, ..Default::default() },
        ];
        let m = match_tracks(&local, &remote, 0.78);
        assert_eq!(m.get(&0), Some(&1));
        assert_eq!(m.get(&1), Some(&0));
        assert_eq!(m.get(&2), None);
        assert_eq!(lucene_escape("AC/DC (live)"), "AC\\/DC \\(live\\)");
    }
}

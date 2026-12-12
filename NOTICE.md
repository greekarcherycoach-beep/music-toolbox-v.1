# Third-party notices

* **LAME** (MP3 encoder) is statically linked through the `mp3lame-encoder` / `mp3lame-sys` crates and is
  licensed under the **LGPL-2.1+**. The complete source code of this application is public, so you can rebuild
  and relink it against a different LAME version (`cargo build --release`).
* **egui / eframe**, **lofty**, **symphonia**, **rustfft**, **ureq**, **rustls** and the other crates are MIT /
  Apache-2.0 (or similar permissive) licensed – see `Cargo.lock` for the full list.
* **Phosphor Icons** (via `egui-phosphor`) are MIT licensed.
* Online metadata comes from the public Deezer, iTunes Search, MusicBrainz and Cover Art Archive APIs. Please respect
  their terms of use; the app rate-limits its requests (MusicBrainz: ≤ 1 request/second).

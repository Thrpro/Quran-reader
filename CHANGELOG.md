# Changelog

Changes to the released Quran Mushaf Reader (the native app in `experiments/slint-reader`). Older interface history is in that folder's README. The earlier WebView2 reader's notes are in the `PATCH-NOTES-0.5.x` files.

## Unreleased

- **Recite (beta)**: recite from memory and the Mushaf follows you word by word, hiding words until you recite them and pointing out words that may have been different or skipped. It is off until turned on in Options, under Recite. Its model (72.5 MB) is a one-time download from this project's GitHub release, checked against pinned sizes and SHA-256 hashes, and can be removed again from Options. Listening runs only on your computer. Windows, Linux and Apple-silicon Macs; not Intel Macs.
- Recite's controls sit in the title bar, so the page keeps its full size and nothing covers it. Options can move them to a narrow strip at the side or a bar floating at the bottom.
- Listen: choose how many times to play: once, 2, 3, 5 or 10 times, or until stopped. The choice is saved.
- Seeking while paused now moves the clock and slider straight away, instead of when playback resumes.
- Search shows how many results were found, and **Show more** (or Down arrow past the last row) lists results past the first 80.
- Updated libraries: Slint 1.19.1 (Skia 0.157), HarfRust 0.16.2 and Skrifa 0.50. The Quran pages render identically.
- Building now needs Rust 1.95 or newer.
- Project: Dependabot and a `cargo-deny` advisory and licence check now cover the reader, and the reader is built and tested on every push to `main`. Added `CONTRIBUTING.md` and issue templates, including one for text errors.

## 0.20.0 (preview builds)

- A new recitation engine shared by Windows, Linux and macOS. Changing speed no longer interrupts the sound, and pitch is kept. Downloads use the same folders and formats as before.
- Linux and macOS ports, packaged as AppImage, .deb, .tar.gz and .dmg. These are preview builds.
- Surah search finds names however they are typed ("nahl", "an-nahl", "سورة النحل").
- Page turns work in Retina and 4K full screen.

## 0.19.2 (2026-11-19)

- A new text engine draws pages, fixing several letter-shaping errors and drawing pages about twice as fast.
- Complete tafsir books (Ibn Kathir, Al-Tabari, Al-Qurtubi, Al-Wasit) can be downloaded and read offline.
- Offline listening from the Download manager (Ctrl+D), and listening ranges from the ayah menu.
- Search jumps to a juz, hizb or rub, typed in English or Arabic.
- A guided tour on first launch, regrouped Options, and changeable keyboard shortcuts.
- Settings are backed up, and damaged settings are restored from the last good copy.

## 0.16.0 (2026-11-07)

- The first release of the native app, in Rust and Slint, replacing the WebView2 reader.

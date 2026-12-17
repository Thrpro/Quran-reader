# Changelog

Changes to the released Quran Mushaf Reader (the native app in `experiments/slint-reader`). Older interface history is in that folder's README. The earlier WebView2 reader's notes are in the `PATCH-NOTES-0.5.x` files.

## 0.21.0

- **Turn pages with two fingers** on a trackpad. On a Mac the page follows your fingers and turns, or falls back if you let go early. On Windows one sideways swipe turns one page. A slow swipe finishes the turn slowly, and a quick one is still seen turning. Swipe really fast, several times in a row, and the pages simply change with a soft fade while a label shows the surah and page, for finding a place quickly.
- **Mac menu bar**: Search, Listen and Options are also in the menu bar, with Command shortcuts. The green button opens the app's own full-screen view.
- **Full screen** has larger, labelled buttons at the edge of the screen, now including Recite, which shows your place in the surah while you recite. On a Mac there is no separate exit button, as the green button does that.
- While you listen, a slim player sits below the pages, in the window and in full screen: what is playing, pause, ten seconds back and forward, and your place in the whole surah, with a percentage. It replaces the floating player and the buttons in the title bar, and goes away when the recitation ends.
- Recite's marks stay on the page only while Recite is open.
- The surah name and juz at the top of a page make way when a mark of the first line rises that far, as on page 74. The Quran text itself is drawn as before.
- Pages are prepared faster, settings are no longer saved in the middle of a page turn, and Recite no longer draws neighbouring pages that the next word would make out of date.
- Explanations of buttons are drawn by the app itself, so none can be left behind on the page after its button is gone.
- Page turns start more gently and changing the theme fades smoothly.
- With one page shown, its edge is on the outer side, so right-hand and left-hand pages look different.
- Arabic tafsir has more space between lines and words. Notes under a translation are set apart from it again.
- Listening starts quickly on networks where IPv6 does not work. On the Mac this was seen on, it took 27 seconds before and now takes under one.
- Fixed the surah list's verse count touching the number beside it, and a problem that stopped the macOS app from being built for release.
- Updated `serde_json`, which had three published security advisories.
- **Recite (beta)**: recite from memory and the Mushaf follows you word by word, hiding words until you recite them and pointing out words that may have been different or skipped. It is off until turned on in Options, under Recite. Its model (72.5 MB) is a one-time download from this project's GitHub release, checked against pinned sizes and SHA-256 hashes, and can be removed again from Options. Listening runs only on your computer. Windows, Linux and Apple-silicon Macs; not Intel Macs. A damaged model is recognised and can be downloaded again.
- Recite's controls sit in the title bar, so the page keeps its full size and nothing covers it. Options can move them to a narrow strip at the side or a bar floating at the bottom.
- Listen: choose how many times to play: once, 2, 3, 5 or 10 times, or until stopped. The choice is saved.
- Switching to headphones or a speaker with a different sample rate while listening keeps the right speed and pitch, and starting another recitation quickly can no longer mix in the previous one.
- The page clock no longer interrupts a page turn when the minute changes.
- Seeking while paused now moves the clock and slider straight away, instead of when playback resumes.
- Search shows how many results were found, and **Show more** (or Down arrow past the last row) lists results past the first 80.
- Updated libraries: Slint 1.19.1 (Skia 0.157), HarfRust 0.16.2 and Skrifa 0.50. The Quran pages render identically.
- Building now needs Rust 1.95 or newer.
- Project: Dependabot and a `cargo-deny` advisory and licence check now cover the reader, and the reader is built and tested on every push to `main`. Added `CONTRIBUTING.md` and issue templates, including one for text errors.

## 0.20.0 (preview builds)

- A new recitation engine shared by Windows, Linux and macOS. Changing speed no longer interrupts the sound, and pitch is kept. Downloads use the same folders and formats as before.
- Linux and macOS ports, packaged as AppImage, .deb, .tar.gz and .dmg. These were preview builds.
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

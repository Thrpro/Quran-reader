# Contributing

Thank you for helping. Reports of errors in the Quran text come first, ahead of everything else.

## Reporting a problem

- **A text error** (a wrong letter, mark, word or line): use the **Text error report** issue template. Include the page, line, theme, the "Contextual letter elongation" setting and a screenshot.
- **Anything else:** use the bug report template, or open an issue with what you did, what you expected and what happened.

Please open an issue before starting anything large, so the work isn't duplicated.

## What is where

| Folder | What it is |
|---|---|
| `experiments/slint-reader` | **The released app** (Rust + Slint). Start here. |
| `windows/QuranMushaf.Native/src` | Native modules (rendering, data, audio, tafsir) that the app includes by path. A change here changes the released app. |
| `public-qul` (including `public-qul/experimental/digital-khatt`) | Quran text, fonts, layout and shaped data. Covered by `SOURCE-FILES.sha256` and the release resource manifest. |
| Repository root (`src`, `package.json`) and `windows/QuranMushaf.Rust` | The earlier WebView2 reader. |

## Rules for changes

- **Never change the Quran text or its data as a side effect.** Interface and rendering work must not alter the underlying text. Changes to Quran text or source data must cite authoritative sources and be checked page by page.
- Slint must not shape, substitute or normalise Quran glyphs.
- No accounts, analytics or crash reporting. Any new network connection must be opt-in and listed in `PRIVACY.md`.
- Keep `SOURCE-FILES.sha256` up to date for files you change.

## Building and checking

You need Rust 1.95 or newer; on Windows also the x64 MSVC linker and SDK, and on Linux the libraries listed in `.github/workflows/reader-linux-macos.yml`.

The tests read the Quran metadata from `data/` at the repository root. In a fresh clone, link it to `public-qul/data` first, from the repository root (CI does the same):

```powershell
New-Item -ItemType Junction -Path data -Target public-qul\data
```

```sh
ln -s public-qul/data data    # Linux and macOS
```

Then, from `experiments/slint-reader`, run the same checks as CI. The tests run one at a time, as in CI. On Windows:

```powershell
cargo fmt --all -- --check
cargo clippy --release --locked --target x86_64-pc-windows-msvc --all-targets -- -D warnings
cargo test --release --locked --target x86_64-pc-windows-msvc -- --test-threads=1
```

On Linux and macOS, the same commands without `--target x86_64-pc-windows-msvc`:

```sh
cargo fmt --all -- --check
cargo clippy --release --locked --all-targets -- -D warnings
cargo test --release --locked -- --test-threads=1
```

To check the whole app, run it with `--qa-output <new-folder>` and the `Resources` folder from a release. It compares rendered pages pixel by pixel and checks search, panels and page turns.

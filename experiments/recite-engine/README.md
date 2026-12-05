# Recite engine

On-device recitation following for the Recite mode: microphone audio in, judged words out. Nothing leaves the PC.

## How it works

1. **Listener** (`listener.rs`, `fbank.rs`). The Tilawa streaming Zipformer CTC model (`spliced-clean@1-int8`, 68 MB, CC BY 4.0) runs on ONNX Runtime on the CPU. It turns audio into *phonemes*, not words, so it cannot quietly "correct" what you said toward the Quran text. It also keeps, for every 40 ms frame:
   - the model's full probability for every sound;
   - whether there was sound at all;
   - how strongly the model sensed speech it could not name.
2. **Reference** (`reference.rs`). Every word of the Quran (Hafs) as phonemes, in its connected form and in the form used when stopping on it (`ref-v2.json`).
3. **Locator** (`locate.rs`). Finds where in the whole Quran the recitation comes from. It works on a skeleton of consonants and long vowels and votes on three-sound sequences, then confirms with an edit distance. A leading isti'adha or basmala is skipped. Among equally good places it prefers the one nearest the page on screen, and with repeated phrases it waits until the passage is unambiguous.
4. **Follower** (`follow.rs`). Locates first, then follows with the tracker. If the tracker loses the reciter for a while, the follower locates again, so jumping to another surah mid-session works.
5. **Tracker** (`tracker.rs`). Aligns the heard phonemes with the expected words. It deliberately leans toward not flagging:
   - **Wrong** has two routes:
     - clearly different consonants were heard with confidence;
     - or one letter or short vowel was changed (see *Judging each sound* below).
   - Vowel length, madd, ghunna, stopping forms and a joining hamza are never evidence of a wrong word.
   - **Skipped** needs silence where the word belongs. If the model sensed speech there but could not name it, the word was probably said and not recognised, and it is reported as Unclear.
   - **Unclear** words are accepted and never counted as mistakes.
   - Repeats and restarts are followed silently. A flagged word that is recited correctly afterwards becomes **Corrected**.
   - After repeated trouble the tracker reports **Lost** and withdraws its last flags.

### Judging each sound (`judge.rs`)

A letter or vowel counts as changed only when two things agree:

1. the listener's own transcript of the word shows the change;
2. its full probabilities explain the audio clearly better with the change than with any accepted pronunciation of the word (joined, stopped, with or without a joining hamza, with a shortened ending).

The sounds heard just before and after the word are part of both readings, so first letters and final vowels are compared in their real surroundings. Evidence needed, in nats:

| | Letter | Inner vowel | Final vowel |
|---|---|---|---|
| Normal (`NORMAL`) | 3.5 | 3 | 3 |
| Strict (`STRICT`) | 2 | 1.5 | 1.5 |

The first sound after a pause needs twice as much. A final vowel is only judged when the word is joined to the next one. Dropped and added letters are measured but not judged (limits are infinite): judging them gave far too many false flags. Long against short vowels, shadda, madd and tajweed are not judged.

## Measured results

### Following correct and altered recitation

8 professional reciters, Al-Fatiha and Ad-Duha, built by `recite-bench`:

- **Correct recitation:** clean, noisy, quiet, faster or slower voice, echoey room with a cheap mic, long pauses.
- **Going back:** repeats and restarts.
- **Altered recitation:** a skipped word, a word swapped for another word of the passage, a skipped ayah.

The numbers are in the latest run under `work/recite/bench`.

### One-sound mistakes

`recite-tune`, r3 model. Limits were chosen on Alafasy, Maher, Ghamadi, Sudais and half the amateur sessions. The table is the other half: Husary, Minshawi, Abdul Basit, Hudhaify and the remaining amateur sessions. Three fixes (joined ayah endings, long madd taken for silence, first sound after a pause) were made after seeing this half's false flags, so its false-flag count is somewhat optimistic.

| Held-out half | Old rules, normal | New, normal | New, strict |
|---|---|---|---|
| Consonant changed (256) | 45% | 81% | 87% |
| Vowel inside the word (38) | 0% | 82% | 82% |
| Final vowel (42) | 2% | 52% | 57% |
| False flags, professional voices, clean and degraded (8,692 words) | 4 | 4 | 14 |
| False flags, amateur (1,150 words, incl. a room-echo copy of each) | not split | 2 | 6 |

The amateur recordings may contain real slips, which count as false flags here.

### Finding the place

351 single-ayah clips, 8 reciters, no hint:

- 276 were located on the exact first word, typically after 3.4 s of audio.
- 6 were located a word or so off (some late, some early); the tracker treats the word before a located start as optional.
- The 69 not located were all very short ayahs heard on their own (يس, والضحى, الله الصمد); continuing to recite resolves them.

## Test tools

Build with `--features cli`; add `live` for the microphone. The commands need the model files in `work/recite`, which is not in git.

```
recite-cli <model-dir> <ref-v2.json> decode <audio>...                  # phonemes heard
recite-cli <model-dir> <ref-v2.json> follow <surah:ayah> <audio>...     # judged words from a known start
recite-cli <model-dir> <ref-v2.json> anywhere <audio>...                # locate, then follow
recite-cli <model-dir> <ref-v2.json> locate <audio>...                  # where each recording is from
recite-cli <model-dir> <ref-v2.json> live <surah:ayah> [save-dir]       # microphone
recite-cli <model-dir> <ref-v2.json> confusions <clips-dir>             # listener error statistics
recite-bench  <model-dir> <ref> <clips-dir> <reciter> <surah> <first> <last> [stride]
recite-tune   cache|eval ...                                             # fast tuning set for the judging rules (see the file)
recite-subtle <model-dir> <ref> <clips-dir> <reciter> [max-cases]       # one-sound mistakes, threshold sweep
```

Environment variables:

- `RECITE_ONLY=<label>` runs one benchmark case.
- `RECITE_VERBOSE=1` and `RECITE_DEBUG=1` trace decisions.

## Limits

- Hafs only.
- Catches wrong and skipped words, and most changed letters and inner vowels, about half of changed final vowels. Dropped or added letters, long/short vowels, shadda and tajweed are not caught.
- Tested on professional reciters with simulated degradation, not yet on learners or children. Sessions saved from the app (Save session) are the way to tune on real voices.

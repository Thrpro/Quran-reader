# Privacy

Quran Mushaf Reader does not collect, store or send any personal information.
It has no accounts, no analytics, no advertising and no crash reporting.

## What stays on your computer

Your settings, bookmarks, reading position, and any recitations or tafsir books
you download are saved only on your computer, in the `SlintProfile` folder next
to the app. Nothing in that folder is uploaded anywhere. Deleting the folder
removes all of it.

## When the app connects to the internet

The Mushaf itself works fully offline. The app connects to the internet only
when you choose to listen to a recitation, download a tafsir book or download
the Recite model, and only to fetch what you asked for:

| What you choose | Where it comes from |
| --- | --- |
| Verse-by-verse recitations | everyayah.com, verses.quran.foundation |
| Surah recitations and their verse timings | mp3quran.net |
| Tafsir books | api.quran.com |
| The Recite (beta) model, 72.5 MB | github.com (this project's own release), which hands the file over from release-assets.githubusercontent.com or objects.githubusercontent.com |

These requests contain only what is needed to fetch the file, such as the
reciter, surah or book. As with any download, those services can see your IP
address and what was requested; their own privacy policies apply to that.

## Recite (beta) and the microphone

Recite is off until you turn it on in Options. When you press its microphone
button, the app listens through your microphone and recognises the recitation
on your computer. Your voice is not sent anywhere and is not recorded, unless
you press Save session, which saves that session's audio and results only on
your computer (in Documents, in a folder named Quran Recite). Stopping Recite
turns the microphone off. Removing the model in Options deletes the downloaded
files.

## Contact

Questions about privacy can be asked in this repository's
[issues](https://github.com/Thrpro/Quran-reader/issues).

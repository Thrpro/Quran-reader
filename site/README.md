# Project website

This folder is the website at https://thrpro.github.io/Quran-reader/. It is
plain HTML, CSS and JavaScript with no build step: edit `index.html` directly.
The `Website` workflow publishes it whenever it changes on `main`.

The download buttons read the latest release from GitHub when the page loads,
so they need no change for a new release. The version written into
`index.html` is only used if that check fails.

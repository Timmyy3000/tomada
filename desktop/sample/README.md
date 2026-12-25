# The sample film

`Paper boat/` comes with the app and is put in the person's Tomada folder when they first open it (`src-tauri/src/sample.rs`). `film.json` has the SHA-256 of its first file, by which the app knows it, and how many frames that lasts. `picture.webp` is its picture on the first start.

What was said is kept in the project, so the chat can cut its pauses and ums and make captions without the speech model's download of 0.7 GB. A test with the engine sees to that (`src/adapter/engine/__tests__/sampleFilm.integration.test.ts`): if it fails after a change to how speech is kept, make the film again.

## Making it again

`make/` has all of it, and `make/workflow.yml` is the workflow it ran in, on GitHub's machines:

1. `sound.py voice` says each scene with Kokoro 82M, several times where there is an um.
2. `pick.py` has Tomada listen, and takes the first recording whose um it would cut.
3. `sound.py music` makes the guitar and the sea, `pictures.mjs` draws `scenes.js` in Chrome.
4. `film.py` puts the project together, has it listened to once, and tries a copy without the speech model.

Then copy the project, write `film.json` and make `picture.webp` from `picture.png`, 960 wide and without the clouds: the card shows a strip of it, which would cut them.

Once a version with this film is out, its hash has to stay known beside a new one: people keep the copy they have.

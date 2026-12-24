# Speech

`transcribe` finds what is said in a recording, word by word, with a time for each word. It runs on your computer: the footage never leaves it.

## A file

```json
{ "project": "film.toma", "media": "interview.mp4" }
```

```json
{
  "summary": "4 words from 1.012 s to 5.390 s; filler words: 1, repeats: 1",
  "said": [{ "media": "3f…", "name": "interview.mp4", "words": [
    ["Uh,", 1012, 1390, 96, "filler"], ["go", 2010, 2390, 99, "repeat"], ["go", 3010, 3400, 99], ["now.", 5010, 5390, 87]
  ] }],
  "reused": false,
  "credit": "Speech recognition: NVIDIA Parakeet TDT 0.6B v3, CC BY 4.0"
}
```

- **A word** is `[text, start, end, sure]`, with a mark at the end if there is something to say of it. `start` and `end` are whole thousandths of a second. In an edit, write 1012 as `"1012/1000"`. `sure` is how sure the model was, in percent, of the least sure part of the word.
- **Times of a file** are on the file's own clock, as `source_in` counts them.
- **At most 500 words** come at once. `next_start` is there when there are more: ask again with it as `start`. `start` and `end` also pick a part, in seconds: 12 or `"25/2"`, not the thousandths the words have.
- **It is heard once.** The words are kept in the project, so asking again is immediate, also in a copy made with `project_export`. It is no edit: no revision, nothing to undo. Older versions of Tomada open such a project and pass the words by.
- **A long file takes a while**: about a third of its length on four processor cores. What was heard is kept every two minutes, so after a cancel the next call goes on from there.

## As the timeline plays it

```json
{ "project": "film.toma", "clip": "talk" }
{ "project": "film.toma" }
```

With `clip` the words are those the clip plays, and the times are seconds of the timeline. They follow the clip through trims, cuts, moves and changes of speed, backwards too, without listening again. The clip can be the picture that is linked with the sound. A file that was not heard yet is heard first, all of it.

With neither `media` nor `clip` they are the words of every clip that is heard, from the files that were transcribed before. `not_transcribed` names the others. It never starts to listen by itself, because music and long recordings would take their time for nothing.

A word that an edge of a clip goes through belongs to the clip that plays half of it or more, and is marked `cut`.

To take out ums, see [ums and long pauses](#ums-and-long-pauses). To caption what is said, see [captions from speech](captions.md#captions-from-speech).

## Marks

| Mark | |
| --- | --- |
| `filler` | A sound of thinking, such as uh or ähm. Um and er are words in German, Dutch, Portuguese and Danish, so they are marked only where the words around them are English. |
| `repeat` | The next word is the same, at once. |
| `broken_off` | The model wrote it as a word that was not finished. |
| `cut` | An edge of the clip goes through it. |

The words are what was said, not a tidied version: in 80 recordings of people hesitating, the model wrote 43 of 49 fillers and 29 of 32 repeats. It leaves out some, and words that were broken off mostly come out as whole ones, so `broken_off` is rare.

## Ums and long pauses

```json
{ "project": "film.toma", "expected_revision": 12, "list": true }
{ "project": "film.toma", "expected_revision": 12, "clip": "talk", "pause": 0.4, "keep": [31.2] }
```

`speech_tighten` takes the fillers out of what was transcribed, and shortens long pauses, in one edit that one undo takes back. With `list: true` it changes nothing and says what it would do: show that first. Without more it takes everything that is said on the timeline; `clip` takes one clip, `start` and `end` a stretch of the timeline.

- **`pause`** is the longest pause to leave between two words, in seconds, 0.5 unless given. A shorter one stays as it is, and half of what stays is left beside each word. The quiet before the first word and after the last is no pause, nor is a cut to another recording. With `pause: 3600` only fillers go.
- **Only sounds of thinking are fillers**: what `transcribe` marks `filler`. Like, so and you know are words. Give them in `words`, such as `["like", "you know"]`, when the person names them. A phrase goes whole or not at all. With `fillers: false` only pauses go, and `words`.
- **`keep`** has times on the timeline in seconds: the filler or pause there stays.
- **It cuts only where the voice is down.** A filler that runs into the word beside it stays, and so does one the model was less than 60 % sure of, or one beside words that do not sound where the model put them. A pause is cut only where it is quiet. A sound in it that no word was heard for, such as a laugh or a breath, stays, with the quiet beside it. Each is in `left`, with the reason.

The reply has in `out` what went: `[what, start, end, now]`, the words or `pause`, from when to when on the timeline as it was, and where the cut is now, in thousandths of a second.

**The film gets shorter there**, and everything after moves up by as much, on every track:

- Picture and sound that are linked are cut together, and so is another clip that plays the same recording in step, and every clip with transcribed speech.
- What else lies over a cut, such as music or a picture over the talk, goes on through it and ends sooner by as much. A fade stays at its end. A picture and its sound do that together. The list and the cut both name such clips in `notes`: a second camera or microphone that belongs to the talk is out of step afterwards, so link it with the talk first, and it is cut along.
- Captions, titles, their keys and the keys of groups keep their place over what is said. Up to a cut a title or a picture is as it was, and from the cut on as it was after it: what was moving in between jumps, as the talk does.
- A cut is left out and named in `left` where it would take away the whole of a clip, a title or a caption, go through a fade of the talk, bring a picture out of step with its sound, or go through a running `set_motion`, which cannot jump.
- A locked track, group or layer in the way refuses the cut, and nothing is changed. The list says so beforehand.

An hour of talk with 2,068 cuts, 500 captions and 100 titles takes 6 to 8 s, after the sound was read once.

**How much it finds.** People run their ums into the words beside them, and those stay:

| | Ums said | Heard | Taken out | Words lost |
| --- | --- | --- | --- | --- |
| English, 250 short recordings with hesitations read out | 134 | 128 | 41 | none of 5,400 |
| English, ten minutes of a live interview | not counted | 88 | 31 | none of 1,700 |

**In German it does not do yet for ums**: of about 350 in 120 recordings the model wrote down fewer than a quarter as any sound at all, and many of those as um, which is a German word. It shortens pauses there. The other languages were not tried.

**The ums that are left** can go one by one, where the person has listened and wants it. `left` has them as `[what, start, end, why, clip]`, where they are now, and the summary has the edit for the first. Whoever cuts one that nobody listened to says so afterwards, with its time, so that the person can check it. Take the last one first, so that the times of the others stay right:

```json
{ "op": "take_out", "stretches": [["12578/1000", "12620/1000"]], "clips": ["talk"] }
```

The reply to `take_out` says how many clips, captions and layers it changed, and `project_status` with `detail: "full"` where each is. `take_out` takes any stretch out of the film, cuts the clips named and moves up what comes after, by the same rules as above.

## Where a cut is safe

Between two words, where `end` of one and `start` of the next are apart. The model gives times to 80 ms, so each edge is moved to where the sound begins or ends, up to 300 ms away. Where two words run into each other there is no such place and the model's own time stays: listen to such a cut, or look at `media_peaks` around it.

## The download

The first call is refused with the size of the download, about 0.7 GB, and a phrase. Ask the user, and when they agree call again with `download` set to that phrase, word for word. It works as for [cutouts](cutouts.md#the-models): every file is checked by SHA-256 before it is used, in the same folder, once for all projects on the computer. Nothing is loaded from the network after that. A download that is cut off is no loss: the same call again, with the same phrase, goes on where it stopped.

| | For | Licence |
| --- | --- | --- |
| [Parakeet TDT 0.6B v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3), NVIDIA | the words | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| [Silero VAD](https://github.com/snakers4/silero-vad), Silero Team | where somebody speaks | MIT |
| [ONNX Runtime](https://github.com/microsoft/onnxruntime), Microsoft | running them | MIT; on Windows it comes with DirectML, under Microsoft's licence |

Parakeet is used as [converted to ONNX and to 8-bit numbers by istupakov](https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx). Whoever shows the words shows `credit` with them.

Parakeet knows 25 European languages and finds out by itself which one it hears: Bulgarian, Croatian, Czech, Danish, Dutch, English, Estonian, Finnish, French, German, Greek, Hungarian, Italian, Latvian, Lithuanian, Maltese, Polish, Portuguese, Romanian, Russian, Slovak, Slovenian, Spanish, Swedish and Ukrainian.

It runs on the processor and takes about 1.7 GB of memory while it does. With too little free it is refused with `out_of_memory` before it loads anything, and says how much is free. If the memory runs out while it listens, it stops with the same code, and what was heard is kept. The runtime is the one the cutouts use, loaded once.

## Known limits

Measured on public recordings, in English; a word counts as wrong when it differs, is missing or was added:

| | Wrong |
| --- | --- |
| Clean read speech | 2.6 % |
| Conversation, with fillers and repeats | 3.2 % |
| Speech with film music 10 dB under it / 5 dB / as loud | 3.0 % / 3.0 % / 5.3 % |
| Speech with hiss 10 dB under it / 5 dB / as loud | 2.3 % / 5.9 % / 12.7 % |

- **Names and rare words** are the most common mistakes. `sure` is low for many of them, not for all.
- **Two people at once**, or an interpreter over a speaker: the words of both come mixed, in both languages, without saying whose they are. Nothing tells speakers apart.
- **The model can fall silent** in the middle of speech. Where a second or more of speech brought no word it is asked again, which finds most of it. A long gap between words in a stretch that is loud is worth a look.
- **Edges**: on single words with a pause between them half the edges were within 10 ms, and a soft beginning or end can be off by about a tenth of a second. In running speech there is often no edge to find.
- **It can slip into another language**, most often in the first seconds after a pause, and spell German as if it were English. Where most words of a stretch are guesses it is asked again, with what was said before, and the surest answer is kept. That mends some of it. What is left has a low `sure` nearly throughout.
- French read aloud had 2.5 % wrong words, German 8.7 %, most of them in two such stretches. The other 22 languages were not measured.
- On Windows the speech model runs on the processor too, not on the graphics card.

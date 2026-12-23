# Text that changes with time

A counting number and words that come one by one are each **one text layer**. It is laid out by the engine, so changing a word moves the ones after it, and a person can still edit it as a line.

## A number that counts

```json
[{ "op": "add_text", "id": "n", "text": "{number} %", "number": { "decimals": 0 }, "font": "<hash>", "size_px": 160, "x": 960, "y": 600, "align": "center", "start": 1, "duration": 4 },
 { "op": "set_keyframes", "layer": "n", "property": "number", "keys": [{ "at": 0, "value": 0 }, { "at": 2, "value": 100, "ease": "ease_out" }] }]
```

- `{number}` stands once in the text, where the number goes. The words round it are edited like any others.
- The number's keys are ordinary keys, in seconds from the moment the layer appears: from, to, easing, holds, and as many as you like. Without keys it is `value`, 0 when left out.
- `decimals` is how many digits come after the point, 0 to 6. It is written without separators.
- Every digit takes the same room, so what stands beside the number does not jitter. With `align` `left` only another digit moves it.

## Words on the beat

```json
{ "op": "add_text", "id": "line", "text": "these five words land here", "word_times": [0, "1/2", 1, "3/2", 2], "font": "<hash>", "size_px": 90, "x": 960, "y": 600, "align": "center", "start": 3, "duration": 4 }
```

- One time for each word, in the order they are read, in seconds from the moment the layer appears. A word fades in over a tenth of a second from its time on.
- The line is laid out whole from the start, so nothing moves while words come.
- After `edit_text` or `update_text` the line is laid out again and the times stay with their places: the third word comes at the third time. Words past the last time come with it, and times with no word are kept unused.
- `update_text` with other `word_times` changes them, and an empty list shows all words from the start.
- `render_sheet` with `of` shows the frame at which each word is there.

Both go with a motion, position and scale keys, groups and effects, and with each other: the placeholder counts as one word. A layer has one number and one line. Words only come this way; to take them away, fade or end the whole layer.

A project that uses either needs contract 0.49.0. An older engine answers `newer_format`.

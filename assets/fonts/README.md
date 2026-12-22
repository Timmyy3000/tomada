# Bundled fonts

The engine draws captions with these when a caption style names no font,
or when the named font lacks a character.

`DMSans-400.ttf` … `DMSans-700.ttf` are static instances of DM Sans
(optical size 14, weights 400, 500, 600 and 700), cut from the variable
`DMSans[opsz,wght].ttf` in [google/fonts](https://github.com/google/fonts/tree/main/ofl/dmsans)
with `fontTools.varLib.instancer`. DM Sans is © 2014 The DM Sans Project
Authors and licensed under the SIL Open Font License 1.1, in `OFL-DMSans.txt`.

`NotoSans-400.ttf` … `NotoSans-700.ttf` are the fallback for characters DM
Sans lacks: static instances of Noto Sans (width 100, the same four
weights), cut from the variable `NotoSans[wdth,wght].ttf` in
[google/fonts](https://github.com/google/fonts/tree/main/ofl/notosans) and
subset with `fontTools.subset` to Basic Latin, Latin-1, Latin Extended-A and
-B, combining marks, Greek and Coptic, Cyrillic, Cyrillic Supplement and
Latin Extended Additional. Noto Sans is © 2022 The Noto Project Authors and
licensed under the SIL Open Font License 1.1, in `OFL-NotoSans.txt`.

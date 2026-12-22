# History and snapshots

A `.toma` project stores every committed edit as a revision: its parent, its operations, the operations that undo it and the hash of the state it reached. The state itself is not the record. It is rebuilt by applying the operations along a revision's ancestry, and after each revision the result must hash to what was committed. A stored operation changed behind the engine's back makes the file refuse to replay with `corrupt`.

Replaying from the first revision costs more as a project grows, so two shortcuts skip the oldest part of the ancestry. Neither is trusted on its own word.

## What is checked before a shortcut is taken

Each revision has a history hash: a SHA-256 over its number, parent, stored operations and state hash, chained with the history hash of its parent, starting from the project's first state. Two histories share that hash only if every stored row up to that revision is the same, byte for byte.

- **In one process.** The engine keeps the last 16 states it rebuilt, each with its history hash. A later read through that revision starts there if the hash, recomputed from the rows now in the file, still matches.
- **In the file.** A commit or undo stores the state it reached in the `snapshots` table when 32 revisions lie between it and the nearest snapshot behind it. A snapshot holds the revision number, its history hash and the state as JSON. A read uses the nearest snapshot on the ancestry when both of these hold:
  1. its history hash equals the one recomputed from the stored rows, and
  2. the state it holds parses and hashes to the state hash that revision committed.

Every revision after the starting point is applied and checked as always. A snapshot that fails either test is passed over for the one before it. With none left, the history is replayed from the first revision. So a damaged, stale or deleted snapshot costs time, never a wrong state, and a changed history is refused with or without snapshots.

`project_replay` takes no shortcut for its verification. It rebuilds every revision on every branch from the first one.

## What snapshots are not

- They are not history. Deleting the table, or any row in it, loses nothing. The next commit far enough from a snapshot writes a new one.
- They are not written by reads. Only a commit or an undo writes one, in the same transaction as its revision.
- They do not grow without bound. The file keeps the 8 newest. Reading an old revision far from all of them replays from an older snapshot on its ancestry, or from the start.
- They are not a defence against someone who rewrites the file on purpose. The history hash has no secret in it. A person who changes an old operation and then rewrites the snapshots' history hashes to match gets a file whose newest revisions read without complaint, while `project_replay` and any read from before the snapshot still refuse it. Without snapshots the same person would have to recompute every later state hash instead. Both catch damage and edits made outside the engine, not forgery; run `project_replay` when a file comes from somewhere you do not trust.
- A snapshot whose stored state is damaged can delay the next snapshot by up to 32 revisions in a process that already holds a newer state. It is passed over either way.

## Reading it

`history_list` with a `limit` gives a page of a branch's steps, the newest first, without their operations:

```json
{"name":"history_list","arguments":{"project":"film.toma","limit":50}}
{"branch":"main","total":1015,"next":965,"steps":[
  {"revision":1014,"kind":"undo","undoes":1013,"label":"voice, music and effects","author":"claude-code","at":"2026-12-22T17:03:11.250Z","changes":{"audio_clips":{"removed":68}}}, ...]}
```

- `next` goes in `before` for the page that follows. `branch` lists another branch: its own line, back to the first step.
- `at` is when the step was made, in UTC. Steps made before contract 0.45.0 have none, because the file does not say.
- `changes` counts what the step added, removed and changed: `video_clips`, `audio_clips`, `layers`, `cues` and `transitions`. `other` names further parts that differ. What a step did nothing to is left out.
- `undone` marks an edit that was taken back later. An undo and a redo carry the label of the edit they are about.
- Without `limit`, `before` and `branch`, the tool gives every revision with its operations, as before.

The time and the counts are in a table beside the history, `steps`, as the authors are in theirs. They are no part of any hash, and an older engine passes the table by. For steps from before there was one, the counts are worked out when they are listed; the first list of such a file takes longer.

## Going back to a step

`edit_undo` with `to` makes everything as it was at an earlier revision of the branch:

```json
{"name":"edit_undo","arguments":{"project":"film.toma","expected_revision":1014,"to":870}}
```

It is one new edit. Nothing that came after that revision is lost, undo takes the step back, and it can go to a step that was undone. It goes back whatever is locked, as undo does. What is stored is what differs between the two states, and it must lead to the state hash that revision committed, now and whenever the history is replayed. A project with such a step answers `newer_format` in an engine older than contract 0.45.0.

## Undo and redo

Undo and redo never remove a revision. Each adds one.

- `edit_undo` finds the newest edit on the branch that has not been undone and commits its inverse operations as a revision of kind `undo`, which names the edit in `undoes`.
- `edit_redo` walks back from the tip of the branch. The first undo it meets that no redo has answered is the one it takes back: it commits the undone edit's own operations again as a revision of kind `redo`, which names the undo in `redoes` and carries the edit's label. The state must hash to what the edit reached, or nothing is committed.
- If that walk meets an edit before it meets such an undo, there is nothing to redo and the call fails with `nothing_to_redo`. So a new edit after an undo ends the chance to redo it, as in any editor. The undone edit is still in the history and can be branched from.
- Several undos in a row are redone one call at a time, the last undone first, so edits come back in the order they were made.
- A redo counts as an edit for undo: `edit_undo` after a redo takes that redo back, and `edit_redo` can then make it again.
- The walk follows one branch's own ancestry. An undo on one branch is never redone on another. A branch created at an undo revision has that undo behind it and can redo it on its own.

In the file a redo is an ordinary row of the `revisions` table with `kind` `redo`; the column that holds what an undo undid holds the undo a redo answers. Replay treats it like any revision: apply its operations, check its state hash.

## Compatibility

The table is optional and the project format number did not change.

- A project made before snapshots opens as it always did. Nothing is migrated. It gets its first snapshot on the next commit that is 32 or more revisions from the start.
- A project with snapshots opens in an older build, which ignores the table. Revisions that build adds are checked by the newer one like any others; the snapshots stay valid because rows are only ever added.
- A project that holds a redo does not open in a build older than contract 0.12.0: that build does not know the `redo` kind and reports the file as corrupt, without changing it. A project with no redo in it opens in older builds as before.
- From contract 0.12.0 on, that case has its own error. Every commit, undo and redo records the engine's contract in the file (`written_by` in the `meta` table) when no newer engine has written there. An engine that meets a revision kind or an operation it cannot read, in a file a newer engine has written, fails with `newer_format` and names that contract, instead of `corrupt`. So does a project format number above the one it reads. The file is not changed. An app should tell the user to update, not that the project is damaged. The same thing found in a file no newer engine has written is still `corrupt`.
- A `snapshots` table of some other shape is ignored for reading, and commits still succeed without storing one.

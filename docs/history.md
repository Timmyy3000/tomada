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
  {"revision":1014,"parent":1013,"kind":"undo","undoes":1013,"label":"voice, music and effects","did":["add_clip v1","set_track 1 (role)"],"author":"claude-code","at":"2026-12-22T17:03:11.250Z","changes":{"audio_clips":{"removed":68}}}, ...]}
```

- `next` goes in `before` for the page that follows. `branch` lists another branch: its own line, back to the first step.
- `at` is when the step was made, in UTC. Steps made before contract 0.45.0 have none, because the file does not say.
- `changes` counts what the step added, removed and changed: `video_clips`, `audio_clips`, `layers`, `cues` and `transitions`. `other` names further parts that differ. What a step did nothing to is left out. Only a step the file has no counts for and that cannot be made again to count it has no `changes` at all, and with it those up to the next snapshot; their rows are listed all the same.
- `undoes`, `redoes` and `restores` name the edit an undo took back, the undo a redo took back, and the revision a step made everything as it was at. `parent` is the step before. `batch_id` is the key a client committed the step with.
- `did` has the first eight operations of a step, each with what it was for and the fields it changed, such as `update_text title (color, size_px, y)`, and how many more there were. A field given with the value it had already is not named. Of keys it is the property. An undo has those of the edit it took back: say what an undo changed by these, not by the label.
- `undone` marks an edit or redo that an undo took back and whose work is not there now. When a redo, or going back to a step that had it, brings the work back, the mark goes. Work a client makes again as a new edit of its own is a new step; the mark stays on the old one. An undo and a redo carry the label of the edit they are about.
- Without `limit`, `before` and `branch`, the tool gives every revision with its operations, as before.

The time and the counts are in a table beside the history, `steps`, as the authors are in theirs. They are no part of any hash, and an older engine passes the table by. For steps from before there was one, the counts are worked out when they are listed. The page that first reaches past the snapshots takes longer, since the history is made again from its start; what is passed on the way is kept, so the pages after it do not.

## Going back to a step

`edit_undo` with `to` makes everything as it was at an earlier revision of the branch:

```json
{"name":"edit_undo","arguments":{"project":"film.toma","expected_revision":1014,"to":870}}
```

It is one new edit. Nothing that came after that revision is lost, undo takes the step back, and it can go to a step that was undone. It goes back whatever is locked, as undo does. What is stored is what differs between the two states, and it must lead to the state hash that revision committed, now and whenever the history is replayed. A project with such a step answers `newer_format` in an engine older than contract 0.45.0.

`batch_id` is optional and goes with `to`. It is a retry key as in `edit_apply`: the same call with the same key gives the step already made, with `retried: true`, and a key used for something else is refused with `batch_conflict`. It is kept on the step and listed.

### What an app with its own Redo has to do

`edit_redo` ends at the first edit made after an undo. An app that lets Redo go on after such an edit sends the undone step's operations again through `edit_apply`, marked in `batch_id`. For a step that went back to a revision, that does not work: its operation is `restore_state`, which only the engine makes, and `edit_apply` refuses it. So:

1. **Know such a step by `restores`** in the paged list, or by its one operation `restore_state` with a `revision` in the full one. That is the revision to pass as `to`. An undo of such a step holds the same kind of operation; go by the row of kind `edit`.
2. **Redo of one step** (`again-…`): call `edit_undo` with `to`, the current `expected_revision` and the mark as `batch_id`. Do not put it through `edit_apply`.
3. **Bringing back a group** (`back-…`) that has such a step in it: the last such step decides everything before it. Call `edit_undo` with its `to` and a mark that names it and the steps of the group before it. Then send the steps after it through `edit_apply` as usual, with a mark that names those. Two commits, not one.
4. **Say what it does.** Everything becomes as it was at that revision, so an edit made after the undo, such as a track muted in between, is not in the result. It stays in the history, and one undo brings it back. Making a usual edit again keeps such changes; this does not.
5. **Take "this changes nothing" for done.** The call is refused with `invalid_op` when everything is as it was at that revision already. No step is made.

## Making another version the main one

`branch_to_main` makes everything on `main` as it is at the tip of another branch. New in contract 0.999.0:

```json
{"name":"branch_to_main","arguments":{"project":"film.toma","name":"short-cut","expected_revision":1014}}
```

`expected_revision` is the tip of `main`; when that has moved, the call is refused with `stale_revision`. It is one new edit of `main`, and one undo takes it back. The other branch and the history of `main` stay as they are, and no name changes places, so somebody at work on `main` stays on `main`. Nothing is merged: what was changed on `main` since the two parted is not in the result. It stays in the history. The reply is that of `edit_undo` with `to`, and `batch_id` is a retry key in the same way. When both are alike already there is no new revision, and a note says so.

In the paged list such a step has `restores`, the revision it took, and `branch`, where that was the tip. To go back to it after other edits, call `edit_undo` with `to` the step's own `revision`: `restores` is not in the history of `main`.

Stored is what differs, and it must lead to the state hash which that tip committed, whenever the history is replayed. **A project with such a step answers `newer_format` in an engine older than contract 0.999.0, and undoing the step doesn't change that, as it stays in the history.** One made from a branch that `main` has behind it is stored as going back to a step, which engines from 0.45.0 read.

## Undoing a whole request

An agent often needs several edits for one thing a person asks. These belong together when they are undone.

**How the engine knows.** A call can say which request it is for, in `_meta`:

- `"tomada/request"`: any text, the same for all calls of one request and never used again, such as the chat and its turn. A client that knows its turns sends this.
- `"x-codex-turn-metadata"` with a `turn_id`, and its `session_id`: what Codex sends by itself.

The edits of such calls are marked. Two edits are of one request only when the mark and the author are the same; one without a mark belongs to none. Pauses decide nothing: two requests can follow each other within seconds.

**What `edit_undo` takes back**

| Call | Newest edit | Taken back |
|---|---|---|
| with a mark | is of an earlier request with a mark, by the same author | all edits of that request |
| within the same request | is of that request | that one edit: an agent takes back a step of its own |
| any other | by the same author | that one edit |
| any other | it is not known by whom, or the caller gives no name | that one edit, and `notes` says so |
| any other | by somebody else | nothing: see below. In Tomada's app, where a person presses Undo, that one edit |
| with `from` | any | the edit `from` and all since |

- `notes` in the reply names the author when what was taken back was somebody else's. It also lists what the same author did shortly before, with the call that takes that back too. And it says from when to when there is no video clip any more where there was one before the undo; that goes for `to` as well. A gap that was there already between the same two clips is not named, also when it lies at another time now.
- `undone` lists the edits when there were several, the newest first.
- **Somebody else's edit is the newest:** a call without `from` and `to` undoes nothing. The error names the edit and gives the calls to choose from: one takes back that edit. The other, when the caller has an edit in the film, takes back what the caller did last and everything since. The app is known by its name, `tomada-desktop`; its agents have longer ones.
- **Somebody else's edit in between:** nothing is undone. The error names it and gives two calls: one takes back only what came after it, the other everything since the request began.
- `edit_redo` makes all of it again at once, whoever calls it: `redone` lists the edits. **A client that keeps its own list of steps has to read it:** one call can add several revisions, and `revision` is the last.

In the history each edit still has an undo of its own, written together or not at all. An older engine reads and redoes them one by one. The marks are in a table beside the history, `requests`: a short hash of the author and the request, never the text itself. As with the authors, they are no part of any hash, and an older engine passes the table by. `history_list` with a `limit` gives the mark as `request`.

New in contract 0.76.0.

## Undo and redo

Undo and redo never remove a revision. Each adds one.

- `edit_undo` finds the newest edit on the branch that has not been undone ([several](#undoing-a-whole-request), or none when somebody else made it) and commits its inverse operations as a revision of kind `undo`, which names the edit in `undoes`.
- `edit_redo` walks back from the tip of the branch. The first undo it meets that no redo has answered is the one it takes back: it commits the undone edit's own operations again as a revision of kind `redo`, which names the undo in `redoes` and carries the edit's label. The state must hash to what the edit reached, or nothing is committed.
- If that walk meets an edit before it meets such an undo, there is nothing to redo and the call fails with `nothing_to_redo`. So a new edit after an undo ends the chance to redo it, as in any editor. The undone edit is still in the history and can be branched from.
- Several undos in a row are redone one call at a time, the last undone first, so edits come back in the order they were made. Those made by one call come back with one.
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

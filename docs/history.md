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

## Compatibility

The table is optional and the project format number did not change.

- A project made before snapshots opens as it always did. Nothing is migrated. It gets its first snapshot on the next commit that is 32 or more revisions from the start.
- A project with snapshots opens in an older build, which ignores the table. Revisions that build adds are checked by the newer one like any others; the snapshots stay valid because rows are only ever added.
- A `snapshots` table of some other shape is ignored for reading, and commits still succeed without storing one.

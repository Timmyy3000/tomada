import { useEffect, useRef, useState, type AriaAttributes } from "react";
import type { CaptionSetup } from "../../adapter/client";
import { Button } from "../../components/Button";
import { DialogFrame } from "../../components/DialogFrame";
import { Select } from "../../components/Select";
import { audioChanged, captionTrack, cuesOf, parseSrt } from "../../domain/captions";
import type { Id, Sequence, Track } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { SEP } from "../../domain/time";
import { isAudioTrack, ROLE_LABEL } from "../timeline/trackStyle";
import { Blank, Foot } from "../media/library";
import shared from "../media/library.module.css";
import { Transcript } from "./Transcript";
import styles from "./CaptionsPanel.module.css";

/** Audio tracks with sound on them: what Auto captions can transcribe. */
export const eligibleTracks = (seq: Sequence): Track[] => seq.tracks.filter((t) => isAudioTrack(t) && seq.clips.some((c) => c.trackId === t.id && !c.text));
export const trackLabel = (t: Track) => `${t.ref}${SEP}${ROLE_LABEL[t.role]}`;

/** Seconds as m:ss, for audio time (18H). */
const clock = (s: number) => {
  const t = Math.floor(s);
  return `${Math.floor(t / 60)}:${String(t % 60).padStart(2, "0")}`;
};
const megabytes = (bytes: number) => `${(bytes / 1_000_000).toFixed(bytes < 10_000_000 ? 1 : 0)} MB`;

/**
 * Captions (18), a panel of its own: from nothing (18G) through setup (18B) and transcribing on this device (18H) to
 * the transcript (18C), with no speech (18I), failure, an SRT import and the question before replacing on the way.
 * Where this app can't transcribe, only what needs no transcription is offered.
 */
export function CaptionsPanel() {
  const api = useEditorApi();
  const seq = useEditor((s) => s.project?.sequence);
  const job = useEditor((s) => s.captionJob);
  const [setup, setSetup] = useState(false);
  const [confirm, setConfirm] = useState<(() => void) | null>(null);
  const [importError, setImportError] = useState<string | null>(null);
  const file = useRef<HTMLInputElement>(null);
  if (!seq) return null;

  const cues = cuesOf(seq);
  const tracks = eligibleTracks(seq);
  const locked = seq.captions?.locked ? "The captions track is locked." : null;
  const canGenerate = api.getState().unsupported("transcribe") === null;
  const autoBlocked = locked ?? (tracks.length ? null : "Add audio to generate captions.");
  const importBlocked = api.getState().unsupported("setCaptions") ?? locked;
  // Never silently replace corrections (18H): ask first when there are captions.
  const guarded = (go: () => void) => (cues.length ? setConfirm(() => go) : go());

  const importSrt = async (f: File) => {
    const r = parseSrt(await f.text(), seq.fps);
    if ("error" in r) return setImportError(`Caption ${r.error.cue}: ${r.error.reason}`);
    setImportError(null);
    const keep = seq.captions;
    const captions = keep ? { ...captionTrack(r.cues), style: keep.style, ...(keep.hidden ? { hidden: true } : {}) } : captionTrack(r.cues);
    guarded(() => void api.getState().edit({ type: "setCaptions", captions }, `Imported ${r.cues.length} captions from ${f.name}`, "Import captions"));
  };
  const importButton = (
    <Button variant={canGenerate ? "secondary" : "primary"} disabled={!!importBlocked} title={importBlocked ?? "Captions from an SRT file"} onClick={() => file.current?.click()}>
      Import SRT
    </Button>
  );
  const chooseAudio = () => {
    api.getState().dismissCaptionJob();
    setSetup(true);
  };

  const body = () => {
    if (job?.status === "running") return <Progress />;
    if (job?.status === "noSpeech")
      return (
        <Blank
          id="captions-none"
          title="No speech in this audio"
          actions={
            <>
              <Button variant="primary" onClick={chooseAudio}>
                Choose audio
              </Button>
              {importButton}
            </>
          }
        >
          <p>Choose another sound, or import an SRT file.</p>
        </Blank>
      );
    if (job?.status === "failed")
      return (
        <Blank
          id="captions-failed"
          title="Couldn’t transcribe this audio."
          actions={
            <>
              <Button variant="primary" onClick={() => void api.getState().generateCaptions(job.trackId, job.language)}>
                Try again
              </Button>
              <Button variant="quiet" onClick={chooseAudio}>
                Change settings
              </Button>
            </>
          }
        >
          {job.error && <p>{job.error}</p>}
        </Blank>
      );
    if (setup)
      return (
        <Setup
          tracks={tracks}
          onCancel={() => setSetup(false)}
          onGenerate={(trackId, language) =>
            guarded(() => {
              setSetup(false);
              void api.getState().generateCaptions(trackId, language);
            })
          }
        />
      );
    if (cues.length) return null;
    return (
      <Blank
        id="captions-empty"
        title="No captions yet"
        actions={
          <>
            {canGenerate && (
              <Button variant="primary" disabled={!!autoBlocked} title={autoBlocked ?? "Transcribe a track's speech on this device"} onClick={() => setSetup(true)}>
                Generate
              </Button>
            )}
            {importButton}
          </>
        }
      >
        <p>{canGenerate ? "Tomada can write them from the voices in your film. It runs on this computer, so your audio stays here." : "Import an SRT file, or ask the agent to add captions."}</p>
        {canGenerate && autoBlocked && <p>{autoBlocked}</p>}
      </Blank>
    );
  };
  const shown = body();
  const corrected = cues.filter((c) => c.heard !== undefined && c.heard !== c.text).length;

  return (
    <div className={`${styles.panel} ${shared.thin}`}>
      <input
        ref={file}
        type="file"
        accept=".srt,application/x-subrip"
        hidden
        aria-hidden
        onChange={(e) => {
          const f = e.target.files?.[0];
          e.target.value = "";
          if (f) void importSrt(f);
        }}
      />
      {shown ? (
        <div className={styles.body}>{shown}</div>
      ) : (
        <Transcript
          changed={audioChanged(seq)}
          onGenerate={canGenerate ? () => setSetup(true) : null}
          onImport={() => file.current?.click()}
          autoBlocked={autoBlocked}
          importBlocked={importBlocked}
        />
      )}
      {importError && (
        <Foot role="alert" title="Couldn’t import captions." actions={<Button variant="quiet" onClick={() => setImportError(null)}>Dismiss</Button>}>
          <p>{importError}</p>
        </Foot>
      )}
      {confirm && (
        <DialogFrame
          title="Replace the captions?"
          width={420}
          onClose={() => setConfirm(null)}
          actions={
            <>
              <Button variant="quiet" data-first onClick={() => setConfirm(null)}>
                Cancel
              </Button>
              <Button
                variant="primary"
                onClick={() => {
                  confirm();
                  setConfirm(null);
                  setSetup(false);
                }}
              >
                Replace
              </Button>
            </>
          }
        >
          <p className={styles.question}>
            New captions take the place of {cues.length === 1 ? "the one line" : `all ${cues.length} lines`}
            {corrected > 0 && `, with the ${corrected} you corrected`}. Undo brings them back.
          </p>
        </DialogFrame>
      )}
    </div>
  );
}

/** How far something has come: the line, what is done, and how much that is. Without a percent it runs without a measure. */
function Bar({ label, percent, done, ...aria }: { label: string; percent: number | null; done: string | null } & AriaAttributes) {
  return (
    <div className={styles.progress}>
      <div role="progressbar" aria-label={label} {...aria} className={styles.bar} data-indeterminate={percent === null || undefined}>
        <span style={{ width: `${percent ?? 0}%` }} />
      </div>
      {percent !== null && (
        <div className={styles.progressFoot}>
          <span>{done}</span>
          <span>{Math.floor(percent)}%</span>
        </div>
      )}
    </div>
  );
}

/** 18B: which audio, which language, and the speech model when it isn't on this device yet. */
function Setup({ tracks, onCancel, onGenerate }: { tracks: Track[]; onCancel: () => void; onGenerate: (trackId: Id, language: string) => void }) {
  const api = useEditorApi();
  const selectedTrack = useEditor((s) => s.project?.sequence.clips.find((c) => s.selectedClipIds.includes(c.id) && tracks.some((t) => t.id === c.trackId))?.trackId);
  // The selected eligible track, or the only one; with several and none selected, the choice is explicit.
  const [trackId, setTrackId] = useState<Id | "">(selectedTrack ?? (tracks.length === 1 ? tracks[0]!.id : ""));
  const [setup, setSetup] = useState<CaptionSetup | null>(null);
  const [language, setLanguage] = useState("auto");
  const [download, setDownload] = useState<{ got: number; abort: AbortController } | null>(null);
  // A download stops when setup closes; only then, not on each progress update.
  const downloading = useRef<AbortController | null>(null);
  const [downloadError, setDownloadError] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    void api
      .getState()
      .client.captionSetup?.(api.getState().project!.id)
      .then((s) => {
        if (!live) return;
        setSetup(s);
        if (!s.detect) setLanguage(s.languages[0]?.code ?? "");
      });
    return () => {
      live = false;
    };
  }, [api]);
  useEffect(() => () => downloading.current?.abort(), []);

  const languages = setup ? [...(setup.detect ? [{ value: "auto", label: "Detect automatically" }] : []), ...setup.languages.map((l) => ({ value: l.code, label: l.label }))] : [];
  const model = setup?.model;
  const fetchModel = async () => {
    const abort = new AbortController();
    downloading.current = abort;
    setDownloadError(null);
    setDownload({ got: 0, abort });
    try {
      await api.getState().client.downloadCaptionModel!({ signal: abort.signal, onProgress: (got) => setDownload({ got, abort }) });
      setSetup((s) => (s?.model ? { ...s, model: { ...s.model, installed: true } } : s));
    } catch (e) {
      if (!abort.signal.aborted) setDownloadError(e instanceof Error ? e.message : String(e));
    } finally {
      if (downloading.current === abort) downloading.current = null;
      setDownload(null);
    }
  };

  if (download && model)
    return (
      <Blank title="Downloading the speech model" actions={<Button onClick={() => download.abort.abort()}>Cancel</Button>}>
        <p>Keep this panel open.</p>
        <Bar
          label="Downloading the speech model"
          percent={(download.got / model.bytes) * 100}
          done={`${megabytes(download.got)} of ${megabytes(model.bytes)}`}
          aria-valuemin={0}
          aria-valuemax={model.bytes}
          aria-valuenow={download.got}
        />
      </Blank>
    );
  return (
    <section className={styles.setup} aria-label="Generate captions">
      <div className={styles.field}>
        <span className={styles.label}>Voices from</span>
        <Select
          label="Voices from"
          value={trackId}
          options={[...(trackId ? [] : [{ value: "" as const, label: "Choose audio" }]), ...tracks.map((t) => ({ value: t.id, label: trackLabel(t) }))]}
          onChange={setTrackId}
        />
      </div>
      <div className={styles.field}>
        <span className={styles.label}>Spoken language</span>
        {setup ? <Select label="Spoken language" value={language} options={languages} onChange={setLanguage} /> : <span className={styles.note}>Checking this device…</span>}
      </div>
      {model && !model.installed && <p className={styles.note}>This needs a speech model first: {megabytes(model.bytes)}, once.</p>}
      {downloadError && (
        <p role="alert" className={styles.error}>
          Couldn’t download the speech model. {downloadError}
        </p>
      )}
      <div className={styles.actions}>
        {model && !model.installed ? (
          <Button variant="primary" onClick={() => void fetchModel()}>
            Download model
          </Button>
        ) : (
          <Button variant="primary" disabled={!trackId || !setup} title={trackId ? undefined : "Choose the audio to transcribe"} onClick={() => trackId && onGenerate(trackId, language)}>
            Generate captions
          </Button>
        )}
        <Button variant="quiet" onClick={onCancel}>
          Cancel
        </Button>
      </div>
    </section>
  );
}

const STAGE: Record<string, string> = {
  preparing: "Preparing audio…",
  loading: "Loading speech model…",
  transcribing: "Writing captions",
  finalizing: "Creating captions…",
};

/**
 * 18H: the stage, the track, and the confirmed audio processed out of the total. The percent is floored from those,
 * never from the clock, and shows only once the total is known.
 */
function Progress() {
  const api = useEditorApi();
  const job = useEditor((s) => s.captionJob)!;
  const track = useEditor((s) => s.project?.sequence.tracks.find((t) => t.id === s.captionJob?.trackId));
  const p = job.progress;
  const stage = STAGE[p?.phase ?? "preparing"]!;
  const known = p?.phase === "transcribing" && p.total ? { processed: Math.min(p.processed ?? 0, p.total), total: p.total } : null;
  const percent = known ? Math.floor((known.processed / known.total) * 100) : null;
  return (
    <Blank id="captions-progress" title={stage} actions={<Button onClick={() => api.getState().cancelCaptions()}>Cancel</Button>}>
      {/* Stage changes are announced; the bar itself is read on demand. */}
      <p className="visually-hidden" aria-live="polite">
        {stage}
      </p>
      <p title={track && `From ${trackLabel(track)}`}>You can keep editing.</p>
      <Bar
        label="Transcribing"
        percent={percent}
        done={known && `${clock(known.processed)} of ${clock(known.total)}`}
        aria-valuemin={0}
        aria-valuemax={100}
        {...(percent !== null ? { "aria-valuenow": percent, "aria-valuetext": `${clock(known!.processed)} of ${clock(known!.total)}` } : {})}
      />
    </Blank>
  );
}

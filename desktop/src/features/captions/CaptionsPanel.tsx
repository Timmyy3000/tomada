import { useEffect, useRef, useState } from "react";
import { AudioLines, FileUp } from "lucide-react";
import type { CaptionSetup } from "../../adapter/client";
import { Button } from "../../components/Button";
import { Select } from "../../components/Select";
import { audioChanged, captionTrack, cuesOf, parseSrt } from "../../domain/captions";
import type { Id, Sequence, Track } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { SEP } from "../../domain/time";
import { isAudioTrack, ROLE_LABEL } from "../timeline/trackStyle";
import { Transcript } from "./Transcript";
import styles from "./TextPanel.module.css";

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
 * Captions (18): from nothing (18G) through setup (18B) and transcribing on this device (18H) to the transcript
 * (18C), with no speech (18I), failure, an SRT import and the replace confirm on the way.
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
  const autoBlocked = api.getState().unsupported("transcribe") ?? locked ?? (tracks.length ? null : "Add audio to generate captions.");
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
  const importInput = (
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
  );
  const importButton = (label = "Import SRT") => (
    <Button disabled={!!importBlocked} title={importBlocked ?? "Captions from an SRT file"} onClick={() => file.current?.click()}>
      {label}
    </Button>
  );

  if (confirm) {
    return (
      <section className={styles.state} aria-labelledby="captions-replace">
        <h3 id="captions-replace" className={styles.heading}>
          Replace existing captions?
        </h3>
        <p className={styles.text}>The captions and any corrections you made to them will be replaced. Undo brings them back.</p>
        <div className={styles.actions}>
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
          <Button variant="quiet" onClick={() => setConfirm(null)}>
            Cancel
          </Button>
        </div>
      </section>
    );
  }

  if (job?.status === "running") return <Progress />;

  if (job?.status === "noSpeech") {
    return (
      <section className={styles.state} aria-labelledby="captions-none">
        {importInput}
        <h3 id="captions-none" className={styles.heading}>
          No speech detected
        </h3>
        <p className={styles.text}>Try another audio source or import an SRT file.</p>
        {importError && <ImportError detail={importError} />}
        <div className={styles.actions}>
          <Button
            variant="primary"
            onClick={() => {
              api.getState().dismissCaptionJob();
              setSetup(true);
            }}
          >
            Choose audio
          </Button>
          {importButton()}
        </div>
      </section>
    );
  }

  if (job?.status === "failed") {
    return (
      <section className={styles.state} aria-labelledby="captions-failed">
        <h3 id="captions-failed" className={styles.heading} data-tone="error">
          Couldn’t transcribe this audio.
        </h3>
        {job.error && <p className={styles.text}>{job.error}</p>}
        <div className={styles.actions}>
          <Button variant="primary" onClick={() => void api.getState().generateCaptions(job.trackId, job.language)}>
            Try again
          </Button>
          <Button
            variant="quiet"
            onClick={() => {
              api.getState().dismissCaptionJob();
              setSetup(true);
            }}
          >
            Change settings
          </Button>
        </div>
      </section>
    );
  }

  if (setup) {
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
  }

  if (cues.length) {
    return (
      <>
        {importInput}
        <Transcript
          changed={audioChanged(seq)}
          onGenerate={() => setSetup(true)}
          onImport={() => file.current?.click()}
          autoBlocked={autoBlocked}
          importBlocked={importBlocked}
        />
        {importError && <ImportError detail={importError} />}
      </>
    );
  }

  return (
    <section className={styles.state} aria-labelledby="captions-empty">
      {importInput}
      <h3 id="captions-empty" className={styles.heading}>
        No transcript yet
      </h3>
      <p className={styles.text}>Generate captions on this device or import an SRT file.</p>
      {importError && <ImportError detail={importError} />}
      <div className={styles.actions}>
        <Button variant="primary" disabled={!!autoBlocked} title={autoBlocked ?? "Transcribe a track's speech on this device"} onClick={() => setSetup(true)}>
          <AudioLines size={16} aria-hidden />
          Auto captions
        </Button>
        {importButton()}
      </div>
      {autoBlocked && <p className={styles.meta}>{autoBlocked}</p>}
    </section>
  );
}

function ImportError({ detail }: { detail: string }) {
  return (
    <div role="alert" className={styles.error}>
      <FileUp size={16} aria-hidden />
      <span>
        Couldn’t import captions.
        <br />
        <span className={styles.errorDetail}>{detail}</span>
      </span>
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

  return (
    <section className={styles.state} aria-label="Auto captions">
      <div className={styles.field}>
        <span className={styles.label}>Audio source</span>
        <Select
          label="Audio source"
          value={trackId}
          options={[...(trackId ? [] : [{ value: "" as const, label: "Choose audio" }]), ...tracks.map((t) => ({ value: t.id, label: trackLabel(t) }))]}
          onChange={setTrackId}
        />
      </div>
      <div className={styles.field}>
        <span className={styles.label}>Spoken language</span>
        {setup ? <Select label="Spoken language" value={language} options={languages} onChange={setLanguage} /> : <span className={styles.meta}>Checking this device…</span>}
      </div>
      {model && !model.installed && (
        <div className={styles.model}>
          {download ? (
            <>
              <div role="progressbar" aria-label="Downloading the speech model" aria-valuemin={0} aria-valuemax={model.bytes} aria-valuenow={download.got} className={styles.bar}>
                <span style={{ width: `${(download.got / model.bytes) * 100}%` }} />
              </div>
              <span className={styles.meta}>
                {megabytes(download.got)} of {megabytes(model.bytes)}
              </span>
            </>
          ) : (
            <p className={styles.text}>Captions are made on this device with a speech model of {megabytes(model.bytes)}. Your audio stays here.</p>
          )}
          {downloadError && (
            <p role="alert" className={styles.text} data-tone="error">
              Couldn’t download the speech model. {downloadError}
            </p>
          )}
        </div>
      )}
      <div className={styles.actions}>
        {model && !model.installed ? (
          download ? (
            <Button onClick={() => download.abort.abort()}>Cancel</Button>
          ) : (
            <>
              <Button variant="primary" onClick={() => void fetchModel()}>
                Download model
              </Button>
              <Button variant="quiet" onClick={onCancel}>
                Cancel
              </Button>
            </>
          )
        ) : (
          <>
            <Button variant="primary" disabled={!trackId || !setup} title={trackId ? undefined : "Choose the audio to transcribe"} onClick={() => trackId && onGenerate(trackId, language)}>
              Generate captions
            </Button>
            <Button variant="quiet" onClick={onCancel}>
              Cancel
            </Button>
          </>
        )}
      </div>
    </section>
  );
}

const STAGE: Record<string, string> = {
  preparing: "Preparing audio…",
  loading: "Loading speech model…",
  transcribing: "Transcribing on this device",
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
    <section className={styles.state} aria-labelledby="captions-progress">
      <h3 id="captions-progress" className={styles.heading}>
        {stage}
      </h3>
      {/* Stage changes are announced; the bar itself is read on demand. */}
      <p className="visually-hidden" aria-live="polite">
        {stage}
      </p>
      <div className={styles.progressHead}>
        <span>{track ? trackLabel(track) : "Audio"}</span>
        {percent !== null && <span className={styles.percent}>{percent}%</span>}
      </div>
      <div
        role="progressbar"
        aria-label="Transcribing"
        aria-valuemin={0}
        aria-valuemax={100}
        {...(percent !== null ? { "aria-valuenow": percent, "aria-valuetext": `${clock(known!.processed)} of ${clock(known!.total)}` } : {})}
        className={styles.bar}
        data-indeterminate={percent === null || undefined}
      >
        <span style={{ width: `${percent ?? 0}%` }} />
      </div>
      {known && (
        <span className={styles.meta}>
          {clock(known.processed)} of {clock(known.total)}
        </span>
      )}
      <div className={styles.actions}>
        <Button onClick={() => api.getState().cancelCaptions()}>Cancel</Button>
      </div>
    </section>
  );
}

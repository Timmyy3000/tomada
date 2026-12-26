import { useEffect, useId, useRef, useState, type FocusEvent, type FormEvent, type ReactNode } from "react";
import { ArrowLeftRight, X } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { DialogFrame } from "../../components/DialogFrame";
import { Select, type Option } from "../../components/Select";
import { TextField } from "../../components/TextField";
import {
  aspectText,
  AUDIO_RATES,
  audioLabel,
  CANVAS_PRESETS,
  FRAME_RATES,
  parseTarget,
  patchOf,
  rateLabel,
  validate,
  type Field,
  type SettingsDraft,
} from "./projectSettings";
import { useSaveIn } from "./SaveIn";
import styles from "./ProjectSettingsDialog.module.css";

const CUSTOM = "custom";

type Props = {
  mode: "new" | "edit";
  initial: SettingsDraft;
  /** Throws with a plain-language reason when the engine refuses. `folder`: where a new project goes. */
  onSubmit: (draft: SettingsDraft, folder: string) => Promise<void>;
  onClose: () => void;
};

/**
 * Project settings, for a new project and for an open one: name, canvas size, frame rate, audio rate and an optional
 * target duration. Nothing leaves until Create project or Save changes succeeds; a failure keeps the draft and says why.
 * The caller places the parts: the dialog below, and the Project page of Settings.
 */
export function useProjectForm({ mode, initial, onSubmit, onClose }: Props) {
  // As it was when this opened: what changes under it is not the user's change.
  const [start] = useState(initial);
  const [d, setD] = useState(start);
  const [shown, setShown] = useState<Partial<Record<Field, string>>>({});
  const [failure, setFailure] = useState<string | null>(null);
  const [pending, setPending] = useState(false);
  const [confirm, setConfirm] = useState(false);
  const preset = CANVAS_PRESETS.some(([w, h]) => String(w) === d.width && String(h) === d.height);
  const [custom, setCustom] = useState(!preset);
  const [turn, setTurn] = useState(0);
  const place = useSaveIn(d.name, mode === "new");
  const id = useId();
  const input = (f: Field) => document.getElementById(`${id}-${f}`);
  const errors = validate(d);
  // What Save would send, not the text: a trailing space or 1:30 for 01:30 changes nothing.
  const dirty = Object.keys(patchOf(start, d)).length > 0 || place.chosen;
  const w = Number(d.width);
  const h = Number(d.height);
  const validSize = !errors.width && !errors.height;
  // The last valid size, so the preview holds while a number is half typed.
  const lastSize = useRef<[number, number]>([w, h]);
  if (validSize) lastSize.current = [w, h];
  const [pw, ph] = lastSize.current;

  const set = (patch: Partial<SettingsDraft>) => {
    setD((x) => ({ ...x, ...patch }));
    setFailure(null);
    // An error goes as soon as its field is edited.
    setShown((s) => Object.fromEntries(Object.entries(s).filter(([k]) => !(k in patch))));
  };

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (pending) return;
    const order: Field[] = ["name", "width", "height", "target"];
    const first = order.find((f) => errors[f]);
    if (first) {
      setShown(errors);
      if (first === "width" || first === "height") setCustom(true);
      // After the fields render, so a custom size's inputs exist to take focus.
      requestAnimationFrame(() => input(first)?.focus());
      return;
    }
    setPending(true);
    setFailure(null);
    try {
      if (!(await place.ready())) return setPending(false);
      await onSubmit({ ...d, name: d.name.trim() }, place.folder);
      await place.keep();
    } catch (err) {
      const reason = (err as Error).message;
      setFailure(`${mode === "new" ? "Couldn’t create the project." : "Couldn’t save changes."}${reason ? ` ${reason}` : ""}`);
      setPending(false);
    }
  };

  /** Save changes is off while a value can't be taken, so leaving the field says why. */
  const left = (e: FocusEvent<HTMLFormElement>) => {
    const f = (["name", "width", "height", "target"] as const).find((f) => e.target.id === `${id}-${f}`);
    if (mode === "edit" && f && errors[f]) setShown((s) => ({ ...s, [f]: errors[f] }));
  };

  /** Close or Escape: ask before a changed draft goes. Cancel discards without asking. */
  const dismiss = () => {
    if (pending) return;
    if (!dirty) return onClose();
    setConfirm(true);
  };

  const canvasOptions: Option<string>[] = [...CANVAS_PRESETS.map(([pw, ph]) => ({ value: `${pw}x${ph}`, label: `${pw} × ${ph}` })), { value: CUSTOM, label: "Custom…" }];
  const rates: Option<string>[] = FRAME_RATES.some((r) => r.value === d.rate) ? FRAME_RATES : [...FRAME_RATES, { value: d.rate, label: rateLabel(d.rate) }];
  const audios: Option<string>[] = (AUDIO_RATES.includes(d.audioRate) ? AUDIO_RATES : [...AUDIO_RATES, d.audioRate].sort((a, b) => a - b)).map((r) => ({ value: String(r), label: audioLabel(r) }));
  const target = parseTarget(d.target);
  const sizeError = shown.width ?? shown.height;
  const sizeAria = (f: "width" | "height") => (shown[f] ? { "aria-invalid": true, "aria-describedby": `${id}-size-error` } : {});
  const row = (label: string, children: ReactNode) => (
    <div className={styles.row}>
      <span className={styles.label}>{label}</span>
      <div className={styles.value}>{children}</div>
    </div>
  );
  const swap = pw !== ph && (
    <IconButton
      label="Swap width and height"
      onClick={() => {
        set({ width: d.height, height: d.width });
        setTurn((t) => t + 1);
        // 2160 × 3840 isn't a preset: show it as a custom size rather than a select with nothing chosen.
        if (!CANVAS_PRESETS.some(([pw, ph]) => String(pw) === d.height && String(ph) === d.width)) setCustom(true);
      }}
    >
      <ArrowLeftRight size={16} />
    </IconButton>
  );
  const formId = `${id}-form`;
  // Save changes needs a valid change; Create project stays available so a submit can point at what's wrong.
  const blocked = pending || (mode === "edit" && (!dirty || Object.keys(errors).length > 0));

  const fields = (
    <form id={formId} onSubmit={submit} onBlur={left} className={styles.form} noValidate>
      {row(
        "Name",
        <div className={styles.line}>
          <TextField id={`${id}-name`} label="Name" value={d.name} why={shown.name} autoComplete="off" spellCheck={false} data-first onChange={(e) => set({ name: e.currentTarget.value })} />
        </div>,
      )}
      {mode === "new" && row("Save in", place.field)}
      {row(
        "Canvas size",
        <>
          <div className={styles.line} role="group" aria-label="Canvas size">
            {custom ? (
              <>
                <TextField id={`${id}-width`} label="Width in pixels" unit="wide" inputMode="numeric" value={d.width} onChange={(e) => set({ width: e.currentTarget.value })} {...sizeAria("width")} />
                <span aria-hidden className={styles.times}>
                  ×
                </span>
                <TextField
                  id={`${id}-height`}
                  label="Height in pixels"
                  unit="high"
                  inputMode="numeric"
                  value={d.height}
                  onChange={(e) => set({ height: e.currentTarget.value })}
                  onBlur={(e) => {
                    // A size typed back to a preset returns to the presets.
                    const next = e.relatedTarget as Element | null;
                    if (next?.id !== `${id}-width` && CANVAS_PRESETS.some(([pw, ph]) => String(pw) === d.width && String(ph) === d.height)) setCustom(false);
                  }}
                  {...sizeAria("height")}
                />
              </>
            ) : (
              <>
                <Select
                  label="Canvas size"
                  value={`${d.width}x${d.height}`}
                  options={canvasOptions}
                  onChange={(v) => {
                    if (v === CUSTOM) {
                      setCustom(true);
                      requestAnimationFrame(() => input("width")?.focus());
                    } else {
                      const [nw, nh] = v.split("x");
                      set({ width: nw!, height: nh! });
                    }
                  }}
                />
                <span className={styles.well} aria-hidden>
                  <span key={turn} className={styles.outline} data-turn={turn > 0 || undefined} style={{ width: (37.5 * pw) / Math.max(pw, ph * 1.25), height: (37.5 * ph) / Math.max(pw, ph * 1.25) }} />
                </span>
              </>
            )}
            {swap}
          </div>
          {sizeError ? (
            <p id={`${id}-size-error`} className={styles.error} role="alert">
              {sizeError}
            </p>
          ) : (
            <p className={styles.helper}>{aspectText(pw, ph)}</p>
          )}
        </>,
      )}
      {row("Frame rate", <div className={styles.line}><Select label="Frame rate" value={d.rate} options={rates} onChange={(rate) => set({ rate })} /></div>)}
      {row("Audio rate", <div className={styles.line}><Select label="Audio rate" value={String(d.audioRate)} options={audios} onChange={(r) => set({ audioRate: Number(r) })} /></div>)}
      {row(
        "Target duration",
        <>
          <div className={styles.line}>
            <TextField
              id={`${id}-target`}
              label="Target duration"
              placeholder="Optional"
              inputMode="numeric"
              value={d.target}
              why={shown.target}
              onChange={(e) => set({ target: e.currentTarget.value })}
              {...(shown.target ? {} : { "aria-describedby": `${id}-target-help` })}
            />
            {d.target && (
              <IconButton
                label="Clear the target duration"
                onClick={() => {
                  set({ target: "" });
                  input("target")?.focus();
                }}
              >
                <X size={15} />
              </IconButton>
            )}
          </div>
          {!shown.target && (
            <p id={`${id}-target-help`} className={styles.helper}>
              {target === null ? "Follows the current edit" : "Minutes and seconds"}
            </p>
          )}
        </>,
      )}
      {failure && (
        <p className={styles.error} role="alert">
          {failure}
        </p>
      )}
      {/* Enter in a field submits through this; the button seen is in the dialog's foot, outside the form. */}
      <button type="submit" hidden disabled={blocked} tabIndex={-1} />
    </form>
  );

  const footer = (
    <>
      <Button onClick={onClose} disabled={pending} variant="quiet">
        Cancel
      </Button>
      <Button type="submit" form={formId} variant="primary" disabled={blocked}>
        {pending ? (mode === "new" ? "Creating…" : "Saving…") : mode === "new" ? "Create project" : "Save changes"}
      </Button>
    </>
  );

  const question = confirm && (
    <DialogFrame
      alert
      title={mode === "new" ? "Discard new project?" : "Discard changes?"}
      width={400}
      height={172}
      onClose={() => setConfirm(false)}
      actions={
        <>
          <Button variant="quiet" onClick={onClose}>
            Discard
          </Button>
          <Button variant="primary" data-first onClick={() => setConfirm(false)}>
            Keep editing
          </Button>
        </>
      }
    >
      {mode === "edit" && <p>{start.name} keeps the settings it had.</p>}
    </DialogFrame>
  );

  return { fields, footer, question, dismiss, dirty };
}

/** New project. An open one's settings are a page of Settings. */
export function ProjectSettingsDialog(props: Omit<Props, "mode">) {
  const form = useProjectForm({ ...props, mode: "new" });
  useEffect(() => {
    const el = document.activeElement;
    if (el instanceof HTMLInputElement) el.select();
  }, []);
  return (
    <>
      <DialogFrame
        title="New project"
        width={480}
        height={560}
        onClose={form.dismiss}
        actions={form.footer}
      >
        <div className={styles.inDialog}>{form.fields}</div>
      </DialogFrame>
      {form.question}
    </>
  );
}

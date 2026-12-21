import { useEffect, useId, useRef, useState, type FormEvent, type KeyboardEvent } from "react";
import { ArrowLeftRight, CircleAlert, X } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { Select, type Option } from "../../components/Select";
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
import styles from "./ProjectSettingsDialog.module.css";

const FOCUSABLE = 'button:not([disabled]), input:not([disabled]), [tabindex]:not([tabindex="-1"])';
const CUSTOM = "custom";

/**
 * Project settings (group 23, frames 76787 / 76845): one dialog for a new project and for an open one. Name, canvas
 * size, frame rate, audio rate and an optional target duration. Nothing leaves the dialog until Create project or
 * Save changes succeeds; a failure keeps the draft and says why next to the footer.
 */
export function ProjectSettingsDialog({
  mode,
  initial,
  onSubmit,
  onClose,
}: {
  mode: "new" | "edit";
  initial: SettingsDraft;
  /** Throws with a plain-language reason when the engine refuses. */
  onSubmit: (draft: SettingsDraft) => Promise<void>;
  onClose: () => void;
}) {
  const [d, setD] = useState(initial);
  const [shown, setShown] = useState<Partial<Record<Field, string>>>({});
  const [failure, setFailure] = useState<string | null>(null);
  const [pending, setPending] = useState(false);
  const [confirm, setConfirm] = useState(false);
  const preset = CANVAS_PRESETS.some(([w, h]) => String(w) === d.width && String(h) === d.height);
  const [custom, setCustom] = useState(!preset);
  const [turn, setTurn] = useState(0);
  const boxRef = useRef<HTMLDivElement>(null);
  /** Where focus was when the discard question opened, to go back to on Keep editing. */
  const back = useRef<HTMLElement | null>(null);
  const fields = useRef<Partial<Record<Field, HTMLInputElement | null>>>({});
  const id = useId();
  const errors = validate(d);
  // What Save would send, not the text: a trailing space or 1:30 for 01:30 changes nothing.
  const dirty = Object.keys(patchOf(initial, d)).length > 0;
  const w = Number(d.width);
  const h = Number(d.height);
  const validSize = !errors.width && !errors.height;
  // The last valid size, so the preview holds while a number is half typed.
  const lastSize = useRef<[number, number]>([w, h]);
  if (validSize) lastSize.current = [w, h];
  const [pw, ph] = lastSize.current;

  useEffect(() => {
    fields.current.name?.focus();
    fields.current.name?.select();
  }, []);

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
      requestAnimationFrame(() => fields.current[first]?.focus());
      return;
    }
    setPending(true);
    setFailure(null);
    try {
      await onSubmit({ ...d, name: d.name.trim() });
    } catch (err) {
      const reason = (err as Error).message;
      setFailure(`${mode === "new" ? "Couldn't create the project." : "Couldn't save changes."}${reason ? ` ${reason}` : ""}`);
      setPending(false);
    }
  };

  /** × or Escape: ask before a changed draft goes. Cancel discards without asking. */
  const dismiss = () => {
    if (pending) return;
    if (!dirty) return onClose();
    back.current = document.activeElement as HTMLElement | null;
    setConfirm(true);
  };

  const keepEditing = () => {
    setConfirm(false);
    // After the box stops being inert.
    requestAnimationFrame(() => (back.current?.isConnected ? back.current : fields.current.name)?.focus());
  };

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === "Escape") {
      e.stopPropagation();
      e.preventDefault();
      if (confirm) keepEditing();
      else dismiss();
      return;
    }
    if (e.key !== "Tab" || !boxRef.current) return;
    const nodes = Array.from(boxRef.current.querySelectorAll<HTMLElement>(FOCUSABLE));
    const first = nodes[0];
    const last = nodes[nodes.length - 1];
    if (!first || !last) return;
    if (e.shiftKey && document.activeElement === first) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && document.activeElement === last) {
      e.preventDefault();
      first.focus();
    }
  };

  const canvasOptions: Option<string>[] = [...CANVAS_PRESETS.map(([pw, ph]) => ({ value: `${pw}x${ph}`, label: `${pw} × ${ph}` })), { value: CUSTOM, label: "Custom…" }];
  const rates: Option<string>[] = FRAME_RATES.some((r) => r.value === d.rate) ? FRAME_RATES : [...FRAME_RATES, { value: d.rate, label: rateLabel(d.rate) }];
  const audios: Option<string>[] = (AUDIO_RATES.includes(d.audioRate) ? AUDIO_RATES : [...AUDIO_RATES, d.audioRate].sort((a, b) => a - b)).map((r) => ({ value: String(r), label: audioLabel(r) }));
  const target = parseTarget(d.target);
  const err = (f: Field) =>
    shown[f] && (
      <p id={`${id}-${f}-error`} className={styles.error} role="alert">
        <CircleAlert size={16} aria-hidden /> {shown[f]}
      </p>
    );
  const invalid = (f: Field) => (shown[f] ? { "aria-invalid": true, "aria-describedby": `${id}-${f}-error` } : {});
  const title = mode === "new" ? "New project" : "Project settings";
  const busy = mode === "new" ? "Creating…" : "Saving…";
  const action = mode === "new" ? "Create project" : "Save changes";
  // Save changes needs a valid change; Create project stays available so a submit can point at what's wrong.
  const blocked = pending || (mode === "edit" && (!dirty || Object.keys(errors).length > 0));

  return (
    <div className={styles.scrim} onMouseDown={(e) => e.target === e.currentTarget && dismiss()}>
      <div ref={boxRef} className={styles.box} role="dialog" aria-modal="true" aria-labelledby={`${id}-title`} onKeyDown={onKeyDown} inert={confirm || undefined}>
        <form onSubmit={submit} className={styles.form} noValidate>
          <div className={styles.head}>
            <h2 id={`${id}-title`} className={styles.title}>
              {title}
            </h2>
            <IconButton label="Close" onClick={dismiss} disabled={pending}>
              <X size={16} />
            </IconButton>
          </div>

          <label className={styles.label} htmlFor={`${id}-name`}>
            Name
          </label>
          <div className={styles.value}>
            <input
              id={`${id}-name`}
              ref={(el) => {
                fields.current.name = el;
              }}
              className={styles.input}
              value={d.name}
              onChange={(e) => set({ name: e.currentTarget.value })}
              autoComplete="off"
              spellCheck={false}
              {...invalid("name")}
            />
            {err("name")}
          </div>

          <span className={styles.label} id={`${id}-canvas`}>
            Canvas size
          </span>
          <div className={styles.value}>
            <div className={styles.canvas}>
              <div className={styles.canvasControls} role="group" aria-labelledby={`${id}-canvas`}>
                {custom ? (
                  <div className={styles.custom}>
                    <input
                      ref={(el) => {
                        fields.current.width = el;
                      }}
                      className={styles.input}
                      inputMode="numeric"
                      aria-label="Width in pixels"
                      value={d.width}
                      onChange={(e) => set({ width: e.currentTarget.value })}
                      {...invalid("width")}
                    />
                    <span aria-hidden className={styles.times}>
                      ×
                    </span>
                    <input
                      ref={(el) => {
                        fields.current.height = el;
                      }}
                      className={styles.input}
                      inputMode="numeric"
                      aria-label="Height in pixels"
                      value={d.height}
                      onChange={(e) => set({ height: e.currentTarget.value })}
                      onBlur={(e) => {
                        // A size typed back to a preset returns to the presets.
                        if (!e.currentTarget.parentElement?.contains(e.relatedTarget as Node) && CANVAS_PRESETS.some(([pw, ph]) => String(pw) === d.width && String(ph) === d.height)) setCustom(false);
                      }}
                      {...invalid("height")}
                    />
                  </div>
                ) : (
                  <Select
                    label="Canvas size"
                    value={`${d.width}x${d.height}`}
                    options={canvasOptions}
                    onChange={(v) => {
                      if (v === CUSTOM) {
                        setCustom(true);
                        requestAnimationFrame(() => fields.current.width?.focus());
                      } else {
                        const [nw, nh] = v.split("x");
                        set({ width: nw!, height: nh! });
                      }
                    }}
                  />
                )}
                <div className={styles.aspect}>
                  <span className={styles.helper}>{aspectText(pw, ph)}</span>
                  {pw !== ph && (
                    <IconButton
                      label="Swap width and height"
                      className={styles.swap}
                      onClick={() => {
                        set({ width: d.height, height: d.width });
                        setTurn((t) => t + 1);
                        // 2160 × 3840 isn't a preset: show it as a custom size rather than a select with nothing chosen.
                        if (!CANVAS_PRESETS.some(([pw, ph]) => String(pw) === d.height && String(ph) === d.width)) setCustom(true);
                      }}
                    >
                      <ArrowLeftRight size={16} />
                    </IconButton>
                  )}
                </div>
              </div>
              <div className={styles.well} aria-hidden>
                <div
                  key={turn}
                  className={styles.outline}
                  data-turn={turn > 0 || undefined}
                  style={{ width: (80 * pw) / Math.max(pw, ph), height: (80 * ph) / Math.max(pw, ph) }}
                />
              </div>
            </div>
            {err("width") ?? err("height")}
          </div>

          <span className={styles.label} id={`${id}-rate`}>
            Frame rate
          </span>
          <div className={styles.value}>
            <Select label="Frame rate" value={d.rate} options={rates} onChange={(rate) => set({ rate })} />
          </div>

          <span className={styles.label} id={`${id}-audio`}>
            Audio rate
          </span>
          <div className={styles.value}>
            <Select label="Audio rate" value={String(d.audioRate)} options={audios} onChange={(r) => set({ audioRate: Number(r) })} />
          </div>

          <label className={styles.label} htmlFor={`${id}-target`}>
            Target duration
          </label>
          <div className={styles.value}>
            <div className={styles.withClear}>
              <input
                id={`${id}-target`}
                ref={(el) => {
                  fields.current.target = el;
                }}
                className={styles.input}
                placeholder="Optional"
                inputMode="numeric"
                value={d.target}
                onChange={(e) => set({ target: e.currentTarget.value })}
                aria-describedby={shown.target ? `${id}-target-error` : `${id}-target-help`}
                {...(shown.target ? { "aria-invalid": true } : {})}
              />
              {d.target && (
                <IconButton
                  label="Clear the target duration"
                  className={styles.clear}
                  onClick={() => {
                    set({ target: "" });
                    fields.current.target?.focus();
                  }}
                >
                  <X size={16} />
                </IconButton>
              )}
            </div>
            {err("target") ?? (
              <p id={`${id}-target-help`} className={styles.helper}>
                {target === null ? "Follows the current edit" : "Minutes and seconds"}
              </p>
            )}
          </div>

          {failure && (
            <p className={styles.failure} role="alert">
              <CircleAlert size={16} aria-hidden /> {failure}
            </p>
          )}
          <div className={styles.actions}>
            <Button onClick={onClose} disabled={pending} variant="quiet">
              Cancel
            </Button>
            <Button type="submit" variant="primary" disabled={blocked}>
              {pending ? busy : action}
            </Button>
          </div>
        </form>
      </div>
      {confirm && (
        <div className={styles.confirm} role="alertdialog" aria-modal="true" aria-labelledby={`${id}-discard`} onKeyDown={onKeyDown}>
          <h3 id={`${id}-discard`} className={styles.confirmTitle}>
            {mode === "new" ? "Discard new project?" : "Discard changes?"}
          </h3>
          <div className={styles.actions}>
            <Button autoFocus onClick={keepEditing}>
              Keep editing
            </Button>
            <Button variant="primary" onClick={onClose}>
              Discard
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}

import { StrictMode, useState, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { FixtureClient } from "../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../state/store";
import { useDraft } from "../useDraft";

/* A hand can be faster than the effects of the field it types in: here nothing waits for them, as act() would. */
const env = globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean | undefined };
let before: boolean | undefined;
beforeEach(() => ([before, env.IS_REACT_ACT_ENVIRONMENT] = [env.IS_REACT_ACT_ENVIRONMENT, false]));
afterEach(() => {
  env.IS_REACT_ACT_ENVIRONMENT = before;
  document.body.replaceChildren();
});

/** Opened by an answer that came later, as in the picture, and `text` typed the moment it is there: before its effects ran. */
async function open(wrap: (page: ReactNode) => ReactNode, text: string) {
  const saved = vi.fn(async (_text: string) => null);
  function Field({ onDone }: { onDone: () => void }) {
    const draft = useDraft<string, string>("are", (text, shown) => (text.trim() && text !== shown ? { value: text } : null), saved, onDone);
    return <input autoFocus value={draft.text ?? "are"} onChange={(e) => draft.type(e.currentTarget.value)} onBlur={() => (draft.text === undefined ? onDone() : draft.commit())} />;
  }
  function Page() {
    const [on, setOn] = useState(true);
    return on && <Field onDone={() => setOn(false)} />;
  }
  const page = document.body.appendChild(document.createElement("div"));
  const root = createRoot(page);
  const there = new Promise<void>((done) => {
    const seen = new MutationObserver(() => {
      const field = page.querySelector("input");
      if (!field) return;
      seen.disconnect();
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(field, text);
      field.dispatchEvent(new Event("input", { bubbles: true }));
      done();
    });
    seen.observe(page, { childList: true, subtree: true });
  });
  root.render(wrap(<StoreContext.Provider value={createEditorStore(new FixtureClient())}><Page /></StoreContext.Provider>));
  await there;
  await settled();
  return { saved, root };
}
const settled = () => new Promise((r) => setTimeout(r, 20));

for (const [name, wrap] of [["", (page: ReactNode) => page], [" in strict mode", (page: ReactNode) => <StrictMode>{page}</StrictMode>]] as const) {
  it(`closes when it is left, also when it was typed in at once${name}`, async () => {
    const { saved } = await open(wrap, "");
    document.querySelector("input")!.blur();
    await settled();
    expect(document.querySelector("input")).toBeNull();
    expect(saved).not.toHaveBeenCalled();
  });

  it(`saves what was typed at once only when it is left, or goes${name}`, async () => {
    const { saved, root } = await open(wrap, "were");
    expect(saved).not.toHaveBeenCalled();
    root.unmount();
    await settled();
    expect(saved).toHaveBeenCalledOnce();
    expect(saved.mock.calls[0]![0]).toBe("were");
  });
}

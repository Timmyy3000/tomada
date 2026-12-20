import { createRoot } from "react-dom/client";
import "@fontsource/dm-sans/400.css";
import "@fontsource/dm-sans/500.css";
import "@fontsource/dm-sans/600.css";
import "../styles/global.css";
import { FixtureClient } from "../adapter/fixtureClient";
import { Timeline } from "../features/timeline/Timeline";
import { createEditorStore, StoreContext } from "../state/store";
import { conformanceProject, PLAYHEAD, SELECTED } from "./fixture";

/**
 * Dev-only page: the timeline alone at the redline's panel size, for visual
 * comparison. ?theme=light|dark, ?w=&h= for the panel size.
 */
const q = new URLSearchParams(location.search);
document.documentElement.dataset.theme = q.get("theme") ?? "dark";
const w = Number(q.get("w") ?? 1096);
const h = Number(q.get("h") ?? 363);

const store = createEditorStore(new FixtureClient(), { project: conformanceProject(), frame: PLAYHEAD, selectedClipIds: SELECTED });

document.body.style.cssText = "margin:0;background:var(--color-canvas)";
createRoot(document.getElementById("root")!).render(
  <StoreContext.Provider value={store}>
    <div data-conformance style={{ width: w, height: h, display: "flex" }}>
      <Timeline />
    </div>
  </StoreContext.Provider>,
);

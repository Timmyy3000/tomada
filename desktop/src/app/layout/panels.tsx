import { createContext, useCallback, useContext, useLayoutEffect, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { MediaPanel } from "../../features/media/MediaPanel";
import { AgentPanel } from "../../features/agent/AgentPanel";
import { HistoryPanel } from "../../features/history/HistoryPanel";
import { PropertiesPanel } from "../../features/properties/PropertiesPanel";
import { PanelBoundary } from "../Failure";
import { ALL_PANELS as PANELS } from "./model";
import { useLayout } from "./store";
import type { PanelId } from "./types";

export const PANEL_LABEL: Record<PanelId, string> = { media: "Media", agent: "Agent", properties: "Properties", history: "History" };

function PanelContent({ panel }: { panel: PanelId }) {
  if (panel === "media") return <MediaPanel docked />;
  if (panel === "agent") return <AgentPanel />;
  if (panel === "history") return <HistoryPanel />;
  return <PropertiesPanel />;
}

interface Host {
  el: HTMLDivElement;
  /** Last scroll offsets inside the panel, restored after the host moves or is shown again. */
  scroll: Map<Element, [number, number]>;
}

interface Hosts {
  hosts: Record<PanelId, Host>;
  park(panel: PanelId): void;
}

const HostsContext = createContext<Hosts | null>(null);

/**
 * Keeps every panel mounted for the life of the editor. Each panel renders once, through a portal,
 * into its own host element; docking only moves that element between slots. Moving or switching
 * tabs therefore never remounts a panel: drafts, scroll, popovers and local state all survive.
 */
export function PanelHosts({ children }: { children: ReactNode }) {
  const [parking, setParking] = useState<HTMLDivElement | null>(null);
  const [hosts] = useState(() => {
    const make = (panel: PanelId): Host => {
      const el = document.createElement("div");
      el.dataset.panelHost = panel;
      el.style.display = "contents";
      const scroll = new Map<Element, [number, number]>();
      el.addEventListener(
        "scroll",
        (e) => {
          const t = e.target as Element;
          if (t instanceof Element) scroll.set(t, [t.scrollTop, t.scrollLeft]);
        },
        true,
      );
      return { el, scroll };
    };
    return Object.fromEntries(PANELS.map((p) => [p, make(p)])) as Record<PanelId, Host>;
  });
  const park = useCallback(
    (panel: PanelId) => {
      if (parking && !parking.contains(hosts[panel].el)) parking.appendChild(hosts[panel].el);
    },
    [hosts, parking],
  );
  // Reset layout scrolls every panel back to the top, except areas marked data-scroll-end (the
  // Agent thread), which go to their newest content as chat apps do. Plain moves keep their
  // scroll. This runs after the panels' own layout effects, so it also wins over offsets they
  // restore themselves.
  const resets = useLayout((s) => s.resets);
  useLayoutEffect(() => {
    if (resets === 0) return;
    for (const p of PANELS) {
      const host = hosts[p];
      for (const el of [...host.scroll.keys(), ...host.el.querySelectorAll("*")]) {
        if (el instanceof HTMLElement && el.hasAttribute("data-scroll-end")) el.scrollTop = el.scrollHeight;
        else if (el.scrollTop) el.scrollTop = 0;
        if (el.scrollLeft) el.scrollLeft = 0;
      }
      host.scroll.clear();
    }
  }, [resets, hosts]);
  // Hosts start parked so panels have a document to mount into before any slot claims them.
  useLayoutEffect(() => {
    if (!parking) return;
    for (const p of PANELS) if (!hosts[p].el.parentNode) parking.appendChild(hosts[p].el);
  }, [hosts, parking]);
  return (
    <HostsContext.Provider value={{ hosts, park }}>
      {children}
      <div ref={setParking} hidden data-panel-parking />
      {PANELS.map((p) => createPortal(<PanelBoundary name={PANEL_LABEL[p]}><PanelContent panel={p} /></PanelBoundary>, hosts[p].el, p))}
    </HostsContext.Provider>
  );
}

function restoreScroll(host: Host) {
  for (const [el, [top, left]] of host.scroll) {
    if (!host.el.contains(el)) {
      host.scroll.delete(el);
      continue;
    }
    if (el.scrollTop !== top) el.scrollTop = top;
    if (el.scrollLeft !== left) el.scrollLeft = left;
  }
}

/**
 * Ref callback for the element a panel should appear in. Claims the panel's host on mount and
 * parks it on unmount (unless another slot already took it). Restores scroll when shown.
 */
export function usePanelSlot(panel: PanelId, shown: boolean) {
  const ctx = useContext(HostsContext);
  if (!ctx) throw new Error("usePanelSlot needs <PanelHosts>");
  const { hosts, park } = ctx;
  const host = hosts[panel];
  const ref = useCallback(
    (slot: HTMLDivElement | null) => {
      if (!slot) return;
      if (host.el.parentNode !== slot) slot.appendChild(host.el);
      restoreScroll(host);
      return () => {
        if (host.el.parentNode === slot) park(panel);
      };
    },
    [host, panel, park],
  );
  useLayoutEffect(() => {
    if (shown) restoreScroll(host);
  }, [shown, host]);
  return ref;
}

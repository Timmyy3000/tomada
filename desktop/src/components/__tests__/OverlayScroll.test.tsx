import { act, fireEvent, render } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { MIN_THUMB, OverlayScroll, thumbGeometry } from "../OverlayScroll";

/** Give an element fake scroll metrics (jsdom has no layout). */
function metrics(el: HTMLElement, m: Partial<Record<"clientHeight" | "scrollHeight" | "clientWidth" | "scrollWidth", number>>) {
  for (const [k, v] of Object.entries(m)) Object.defineProperty(el, k, { configurable: true, get: () => v });
}

// The stylesheet's text (CSS modules resolve to class maps under Vitest, and there's no layout to measure).
const { readFileSync } = (await import("node:fs")) as { readFileSync(path: string, encoding: "utf8"): string };
const css = readFileSync("src/components/OverlayScroll.module.css", "utf8");

const flush = () => act(() => new Promise<void>((r) => setTimeout(r, 30)));

function setup(content: { clientHeight: number; scrollHeight: number; track?: number }) {
  const utils = render(
    <OverlayScroll className="vp" data-testid="vp">
      <p>content</p>
    </OverlayScroll>,
  );
  const vp = utils.getByTestId("vp");
  const wrap = vp.parentElement!;
  const track = wrap.querySelector<HTMLElement>('[data-axis="y"]')!;
  const thumb = track.firstElementChild as HTMLElement;
  metrics(vp, { clientHeight: content.clientHeight, scrollHeight: content.scrollHeight });
  metrics(track, { clientHeight: content.track ?? content.clientHeight - 12 });
  return { ...utils, vp, wrap, track, thumb };
}

describe("thumbGeometry", () => {
  it("draws nothing when the content fits", () => {
    expect(thumbGeometry(200, 200, 0, 188).overflow).toBe(false);
  });
  it("sizes the thumb by the visible share and keeps a minimum", () => {
    expect(thumbGeometry(100, 400, 0, 100)).toEqual({ overflow: true, size: 25, offset: 0 });
    expect(thumbGeometry(100, 10_000, 0, 100).size).toBe(MIN_THUMB);
  });
  it("moves the thumb from the start to the end of the track", () => {
    expect(thumbGeometry(100, 400, 150, 100).offset).toBeCloseTo(37.5);
    expect(thumbGeometry(100, 400, 300, 100).offset).toBe(75);
  });
});

describe("OverlayScroll", () => {
  it("shows a thumb only when the area overflows", async () => {
    const fits = setup({ clientHeight: 200, scrollHeight: 200 });
    fireEvent.scroll(fits.vp);
    await flush();
    expect(fits.wrap).not.toHaveAttribute("data-overflow-y");
    fits.unmount();

    const tall = setup({ clientHeight: 200, scrollHeight: 800, track: 188 });
    fireEvent.scroll(tall.vp);
    await flush();
    expect(tall.wrap).toHaveAttribute("data-overflow-y");
    expect(tall.track).toHaveAttribute("aria-hidden");
  });

  it("tracks scrolling: size follows the visible share, position follows scrollTop", async () => {
    const { vp, thumb } = setup({ clientHeight: 200, scrollHeight: 800, track: 188 });
    fireEvent.scroll(vp);
    await flush();
    expect(thumb.style.height).toBe("47px");
    expect(thumb.style.transform).toBe("translateY(0px)");
    vp.scrollTop = 300;
    fireEvent.scroll(vp);
    await flush();
    // (188 - 47) * 300 / 600
    expect(thumb.style.transform).toBe("translateY(70.5px)");
  });

  it("marks the area as scrolling, then lets the thumb fade", async () => {
    const { vp, wrap } = setup({ clientHeight: 200, scrollHeight: 800 });
    fireEvent.scroll(vp);
    expect(wrap).toHaveAttribute("data-scrolling");
    await act(() => new Promise<void>((r) => setTimeout(r, 800)));
    expect(wrap).not.toHaveAttribute("data-scrolling");
  });

  it("scrolls when the thumb is dragged", async () => {
    const { vp, wrap, track, thumb } = setup({ clientHeight: 200, scrollHeight: 800, track: 188 });
    fireEvent.scroll(vp);
    await flush();
    thumb.getBoundingClientRect = () => ({ top: 10, bottom: 57, left: 0, right: 4, height: 47, width: 4, x: 0, y: 10, toJSON() {} }) as DOMRect;
    fireEvent.pointerDown(thumb, { button: 0, pointerId: 1, clientY: 30 });
    expect(wrap).toHaveAttribute("data-dragging", "y");
    fireEvent.pointerMove(track, { pointerId: 1, clientY: 30 + 47 });
    // 47px of travel over a 141px track is a third of the 600px range.
    expect(vp.scrollTop).toBeCloseTo(200);
    fireEvent.pointerUp(track, { pointerId: 1 });
    expect(wrap).not.toHaveAttribute("data-dragging");
  });

  it("pages when the track beside the thumb is clicked", async () => {
    const { vp, track, thumb } = setup({ clientHeight: 200, scrollHeight: 800 });
    thumb.getBoundingClientRect = () => ({ top: 10, bottom: 57, left: 0, right: 4, height: 47, width: 4, x: 0, y: 10, toJSON() {} }) as DOMRect;
    fireEvent.pointerDown(track, { button: 0, pointerId: 1, clientY: 150 });
    expect(vp.scrollTop).toBe(180);
  });

  it("never reflows the content: native bars are hidden and thumbs sit outside the viewport", async () => {
    const { vp, wrap, track } = setup({ clientHeight: 200, scrollHeight: 800 });
    const before = { className: vp.className, style: vp.getAttribute("style") };
    fireEvent.scroll(vp);
    fireEvent.pointerEnter(wrap);
    await flush();
    // Showing the thumb only flips attributes on the wrapper.
    expect({ className: vp.className, style: vp.getAttribute("style") }).toEqual(before);
    expect(vp.contains(track)).toBe(false);
    expect(track.parentElement).toBe(wrap);
    expect(css).toMatch(/\.viewport\s*{\s*scrollbar-width:\s*none;\s*}/);
    expect(css).toMatch(/\.viewport::-webkit-scrollbar\s*{\s*display:\s*none;\s*}/);
    expect(css).toMatch(/\.track\s*{\s*position:\s*absolute;/);
  });

  it("respects reduced motion: transitions only apply when motion is allowed", () => {
    const outside = css.replace(/@media \(prefers-reduced-motion: no-preference\)\s*{[\s\S]*$/, "");
    expect(outside).not.toMatch(/transition/);
  });
});

describe("overlay scrollbar spec (timeline decisions 17 and 18)", async () => {
  const { readFileSync } = (await import("node:fs")) as { readFileSync(path: string, encoding: "utf8"): string };
  const css = readFileSync("src/components/OverlayScroll.module.css", "utf8");
  it("draws a 4 px muted thumb at 70%, 8 px in from the right or 4 px up from the bottom, and fades over 140 ms after 800 ms idle", async () => {
    const { MIN_THUMB, SCROLL_IDLE_MS } = await import("../OverlayScroll");
    const thumb = /\n\.thumb\s*{([^}]*)}/.exec(css)![1]!;
    expect(thumb).toMatch(/background:\s*var\(--color-text-muted\)/);
    expect(thumb).toMatch(/opacity:\s*0\.7/);
    expect(css).toMatch(/\.track\[data-axis="y"\] \.thumb { top: 0; right: 8px; width: 4px; }/);
    expect(css).toMatch(/\.track\[data-axis="x"\] \.thumb { left: 0; bottom: 4px; height: 4px; }/);
    expect(css).toMatch(/\.track { transition: opacity 140ms ease; }/);
    expect(SCROLL_IDLE_MS).toBe(800);
    expect(MIN_THUMB).toBe(24);
  });
});

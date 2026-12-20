import "@testing-library/jest-dom/vitest";
import { afterEach } from "vitest";
import { cleanup } from "@testing-library/react";
import { useLayout } from "../app/layout/store";

// The layout store is a per-user singleton; start every test from the default layout.
afterEach(() => {
  cleanup();
  useLayout.getState().reset();
});

// jsdom has no media playback; keep calls harmless and observable.
Object.defineProperty(HTMLMediaElement.prototype, "play", { configurable: true, value: () => Promise.resolve() });
Object.defineProperty(HTMLMediaElement.prototype, "pause", { configurable: true, value: () => {} });
Object.defineProperty(HTMLMediaElement.prototype, "load", { configurable: true, value: () => {} });
if (!("ResizeObserver" in globalThis)) {
  (globalThis as unknown as { ResizeObserver: unknown }).ResizeObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
}

import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

/** What the app's page may load. A new address in the app needs its place here, or the installed app alone fails. */
describe("the page's security policy", () => {
  const policy = (JSON.parse(readFileSync("src-tauri/tauri.conf.json", "utf8")) as { app: { security: { csp: Record<string, string> } } }).app.security.csp;

  it("runs only the app's own scripts and styles", () => {
    expect(policy).toMatchObject({ "default-src": "'none'", "script-src": "'self'", "style-src": "'self'" });
    expect(JSON.stringify(policy)).not.toMatch(/unsafe|https?:\/\/\*|https?:[ "]/);
  });

  it("reaches the engine's frames, Tauri and the list of releases, and nothing else outside", () => {
    const releases = new URL(/const RELEASES = "([^"]+)"/.exec(readFileSync("src/features/settings/updates.ts", "utf8"))![1]!).origin;
    const outside = Object.values(policy).join(" ").split(" ").filter((s) => /^https?:/.test(s));
    expect(new Set(outside)).toEqual(new Set(["http://asset.localhost", "http://ipc.localhost", "http://127.0.0.1:*", releases]));
  });
});

import { describe, expect, it } from "vitest";
import { DEFAULT_WORKSPACE_NAME } from "../host";

const { readFileSync } = (await import("node:fs")) as { readFileSync(path: string, encoding: "utf8"): string };
const native = (file: string) => readFileSync(`src-tauri/${file}`, "utf8");

/** The workspace's name is written once for the webview, once for the native side, and in both of its permissions. */
describe("the workspace folder", () => {
  it("is Documents/Tomada everywhere, and the only folder granted", () => {
    expect(DEFAULT_WORKSPACE_NAME).toBe("Tomada");
    expect(native("src/lib.rs")).toContain(`.join("${DEFAULT_WORKSPACE_NAME}")`);
    const { permissions } = JSON.parse(native("capabilities/default.json")) as { permissions: (string | { identifier: string; allow: { path: string }[] })[] };
    const scoped = permissions.filter((p) => typeof p !== "string");
    expect(scoped).toEqual([{ identifier: "fs:scope", allow: [{ path: "$DOCUMENT/Tomada" }, { path: "$DOCUMENT/Tomada/**" }] }]);
    const conf = JSON.parse(native("tauri.conf.json")) as { app: { security: { assetProtocol: { scope: string[] } } } };
    expect(conf.app.security.assetProtocol.scope).toEqual(["$DOCUMENT/Tomada/**"]);
  });

  it("isn't joined by folders an older build was granted: nothing reads its saved scope", () => {
    // tauri-plugin-persisted-scope would grant Documents/Tomada Test again at every start.
    for (const file of ["Cargo.toml", "Cargo.lock"]) expect(native(file)).not.toContain("persisted-scope");
  });
});

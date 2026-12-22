import { describe, expect, it } from "vitest";
import { devApp } from "../../../devApp";

const { readFileSync } = (await import("node:fs")) as { readFileSync(path: string, encoding: "utf8"): string };
const json = (file: string) => JSON.parse(readFileSync(`src-tauri/${file}`, "utf8"));

/** Tomada Dev runs beside the released app and must share nothing with it. */
describe("Tomada Dev's configuration", () => {
  const dev = json("tauri.devapp.conf.json");
  const base = json("tauri.conf.json");

  it("has its own name, identifier, port and icon", () => {
    expect(dev.productName).toBe("Tomada Dev");
    expect(dev.identifier).not.toBe(base.identifier);
    expect(readFileSync("src-tauri/src/dev_app.rs", "utf8")).toContain(`"${dev.identifier}"`);
    expect(dev.build.devUrl).not.toBe(base.build.devUrl);
    expect(dev.build.beforeDevCommand).toContain(`--port ${new URL(dev.build.devUrl).port}`);
    expect(dev.bundle.icon).not.toEqual(base.bundle.icon);
  });

  it("repeats the Windows window (Tauri replaces arrays whole), with its own title", () => {
    expect(dev.app.windows).toEqual([{ ...json("tauri.windows.conf.json").app.windows[0], title: "Tomada Dev" }]);
  });

  it("allows what the released app does, but none of its folders", () => {
    const released = json("capabilities/default.json").permissions as unknown[];
    expect(dev.app.security.capabilities).toHaveLength(1);
    expect(dev.app.security.capabilities[0].permissions).toEqual(released.filter((p) => typeof p === "string"));
    expect(dev.app.security.assetProtocol.scope).toEqual([]);
    expect(JSON.stringify(dev.app.security)).not.toContain("$DOCUMENT");
  });

  it("is off unless its script starts it", () => expect(devApp).toBeNull());
});

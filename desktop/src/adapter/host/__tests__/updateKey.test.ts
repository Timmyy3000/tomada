import { readdirSync, readFileSync } from "node:fs";
import { expect, it } from "vitest";

/*
 * What an installed Tomada takes for ours. The trial of an update uses a key of its own and a server on its own computer:
 * neither may be in a build that ships, and a version tag is built only once these tests have passed.
 */
const OURS = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDBGMjZDODJEQTU3MEQ2NTEKUldSUjFuQ2xMY2dtRDFRcExHWThVZHRuZG9DSXBObnpiek00NkN2OFIvNXI2MHNtVExjTUZ4U3EK";

it("takes only what our key signed for that version, over a safe connection", () => {
  const { plugins } = JSON.parse(readFileSync("src-tauri/tauri.conf.json", "utf8")) as { plugins: { updater: object } };
  expect(plugins.updater).toEqual({ pubkey: OURS, requireSignedVersion: true, windows: { installMode: "passive" } });
  // Those a release is made with, over the one above.
  for (const file of ["release", "windows", "macos", "release.macos"].map((name) => `tauri.${name}.conf.json`)) expect(readFileSync(`src-tauri/${file}`, "utf8"), file).not.toMatch(/updater|pubkey/);
});

it("asks no test server", () => {
  const flows = "../.github/workflows";
  for (const file of readdirSync(flows, { recursive: true, encoding: "utf8" })) expect(readFileSync(`${flows}/${file}`, "utf8"), file).not.toContain("TOMADA_TEST_UPDATES");
});

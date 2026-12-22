import { expect, it } from "vitest";

const { readFileSync } = (await import("node:fs")) as { readFileSync(path: string, encoding: "utf8"): string };

it("gives the web view no way to delete files but the app's own, natively checked", () => {
  for (const file of ["capabilities/default.json", "tauri.devapp.conf.json"]) expect(readFileSync(`src-tauri/${file}`, "utf8")).not.toContain("fs:allow-remove");
  expect(readFileSync("src/adapter/host/host.ts", "utf8")).toContain('ask("remove_scrap"');
});

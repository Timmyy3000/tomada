import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { expect, it } from "vitest";
import { MEDIA_EXTENSIONS } from "../host";

const list = (file: string, name: RegExp) => {
  const text = readFileSync(resolve(process.cwd(), file), "utf8");
  return [...name.exec(text)![1]!.matchAll(/"(\w+)"/g)].map((m) => m[1]!);
};

it("takes every file the engine imports, and the app may open each of them", () => {
  expect([...MEDIA_EXTENSIONS]).toEqual(list("../src/media.rs", /pub const EXTENSIONS: &\[&str\] = &\[([^\]]+)\]/));
  expect(list("src-tauri/src/lib.rs", /const MEDIA_EXTENSIONS: &\[&str\] = &\[([^\]]+)\]/)).toEqual(expect.arrayContaining([...MEDIA_EXTENSIONS]));
});

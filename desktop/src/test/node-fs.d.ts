// The app has no Node types; tests that read source files need only these calls.
declare module "node:fs" {
  export function readFileSync(path: string, encoding: "utf8"): string;
  export function readFileSync(path: string): Uint8Array<ArrayBuffer>;
  export function readdirSync(path: string, options: { recursive: true; encoding: "utf8" }): string[];
}
declare const process: { cwd(): string };

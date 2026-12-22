import { expect, it, vi } from "vitest";

const sent = vi.hoisted(() => [] as { args: { projects: { path: string }[] }; done: () => void }[]);
vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => true,
  convertFileSrc: (p: string) => p,
  invoke: (_command: string, args: { projects: { path: string }[] }) => new Promise<void>((done) => sent.push({ args, done })),
}));

import { host } from "../host";

it("sends what is open one report at a time, so an older one can't land last", async () => {
  void host.reportProjects([]);
  const last = host.reportProjects([{ path: "D:\\film\\cut.toma", branch: "main", revision: 1 }]);
  await vi.waitFor(() => expect(sent).toHaveLength(1));
  await new Promise((r) => setTimeout(r));
  expect(sent).toHaveLength(1);
  sent[0]!.done();
  await vi.waitFor(() => expect(sent).toHaveLength(2));
  sent[1]!.done();
  await last;
  expect(sent[1]!.args.projects[0]!.path).toBe("D:\\film\\cut.toma");
});

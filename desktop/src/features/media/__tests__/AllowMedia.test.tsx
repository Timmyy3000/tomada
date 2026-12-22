import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import type { MediaAsset } from "../../../domain/types";
import { createEditorStore, StoreContext } from "../../../state/store";
import { AllowMedia } from "../AllowMedia";
import { MediaPanel } from "../MediaPanel";

async function setup(answer?: (ids: string[], allow: boolean) => Promise<{ media: MediaAsset[]; note: string | null }>) {
  const client = new FixtureClient();
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  const p = store.getState().project!;
  const [a, b, ...rest] = p.media;
  const asks = (m: MediaAsset, path: string, network: boolean): MediaAsset => ({ ...m, status: "noPreview", asks: { path, network, refused: false } });
  const media = [asks(a!, "\\\\nas\\films\\a.mp4", true), asks(b!, "D:\\Footage\\b.mp4", false), ...rest];
  const said = vi.fn(answer ?? (async (ids: string[], allow: boolean) => ({ media: store.getState().project!.media.map((m) => (!ids.includes(m.id) ? m : allow ? { ...m, status: "ready" as const, asks: undefined } : { ...m, asks: { ...m.asks!, refused: true } })) as MediaAsset[], note: null })));
  Object.assign(client, { answerOutsideMedia: (_project: string, ids: string[], allow: boolean) => said(ids, allow) });
  store.setState({ project: { ...p, media } });
  render(
    <StoreContext.Provider value={store}>
      <MediaPanel />
      <AllowMedia />
    </StoreContext.Provider>,
  );
  return { store, said, user: userEvent.setup({ delay: null }), ids: [a!.id, b!.id] };
}
const dialog = () => screen.queryByRole("dialog", { name: "Allow these files?" });

it("names every file and the computers it would contact, and starts on the answer that allows nothing", async () => {
  const { said, user, ids } = await setup();
  const q = within(dialog()!);
  expect(q.getByText("\\\\nas\\films\\a.mp4")).toBeInTheDocument();
  expect(q.getByText("D:\\Footage\\b.mp4")).toBeInTheDocument();
  expect(q.getByText(/contacts another computer: nas/)).toBeInTheDocument();
  expect(said).not.toHaveBeenCalled();
  expect(q.getByRole("button", { name: "Don’t allow" })).toHaveFocus();
  await user.click(q.getByRole("button", { name: "Allow 2 files" }));
  expect(said).toHaveBeenCalledWith(ids, true);
  expect(dialog()).toBeNull();
});

it("Escape allows nothing and doesn't ask again; Media still offers each file", async () => {
  const { store, said, user, ids } = await setup();
  await user.keyboard("{Escape}");
  expect(said).toHaveBeenCalledWith(ids, false);
  expect(dialog()).toBeNull();
  // The first that needs help is explained at the foot, and so is any other once it is picked.
  expect(screen.getByRole("button", { name: "Allow" })).toBeInTheDocument();
  act(() => store.getState().selectAsset(ids[0]!));
  await user.click(screen.getByRole("button", { name: "Allow" }));
  expect(said).toHaveBeenLastCalledWith([ids[0]], true);
  act(() => store.getState().selectAsset(ids[1]!));
  await user.click(screen.getByRole("button", { name: "Allow" }));
  expect(said).toHaveBeenLastCalledWith([ids[1]], true);
  // One added later is asked about on its own.
  const p = store.getState().project!;
  act(() => store.setState({ project: { ...p, media: [...p.media, { ...p.media[0]!, id: "new", status: "noPreview", asks: { path: "D:\\new.mp4", network: false, refused: false } }] } }));
  expect(within(dialog()!).getByRole("button", { name: "Allow file" })).toBeInTheDocument();
});

it("doesn't stay in the way when the answer fails", async () => {
  const { store, user } = await setup(async () => Promise.reject(new Error("no")));
  await user.click(screen.getByRole("button", { name: "Allow 2 files" }));
  expect(dialog()).toBeNull();
  expect(store.getState().toast).not.toBeNull();
});

it("looks again by itself for an allowed file whose disk is slow, until it is found", async () => {
  vi.useFakeTimers();
  try {
    const client = new FixtureClient();
    const store = createEditorStore(client);
    await store.getState().openProject("p-walkthrough");
    const p = store.getState().project!;
    const slow: MediaAsset = { ...p.media[0]!, status: "analyzing", looking: true };
    const looked = vi.fn(async () => (looked.mock.calls.length < 2 ? [slow] : [p.media[0]!]));
    Object.assign(client, { lookAgain: looked });
    store.setState({ project: { ...p, media: [slow] } });
    render(
      <StoreContext.Provider value={store}>
        <MediaPanel />
        <AllowMedia />
      </StoreContext.Provider>,
    );
    expect(screen.getByRole("option")).toHaveTextContent("Still looking");
    for (let i = 0; i < 4; i++) await act(() => vi.advanceTimersByTimeAsync(2000));
    expect(looked).toHaveBeenCalledTimes(2);
    expect(store.getState().project!.media[0]!.status).toBe(p.media[0]!.status);
  } finally {
    vi.useRealTimers();
  }
});

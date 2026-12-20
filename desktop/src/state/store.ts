import { createContext, useContext } from "react";
import { createStore, useStore, type StoreApi } from "zustand";
import type { TomadaClient } from "../adapter/client";
import { useLayout } from "../app/layout/store";
import type { Capability, EditResult, ImportResult } from "../adapter/client";
import { clampFrame, formatCompact } from "../domain/time";
import { sequenceDuration, type EditOp } from "../domain/edits";
import { placeAssetsOps } from "../features/timeline/editMath";
import type {
  AgentConnection,
  Chat,
  ContextReference,
  Frames,
  Id,
  Project,
  RecentProject,
  SaveState,
} from "../domain/types";

export type Theme = "system" | "light" | "dark";
/** Kept for callers of setDockTab; panel placement lives in the layout store. */
export type DockTab = "agent" | "properties";
export type RailTool = "media" | "audio" | "text" | "effects" | "more";


export interface SourcePreview {
  assetId: Id;
  frame: Frames;
  markIn: Frames | null;
  markOut: Frames | null;
}

export interface Toast {
  id: number;
  text: string;
  undoable: boolean;
}

export interface EditorState {
  client: TomadaClient;

  /* App */
  screen: "home" | "editor";
  theme: Theme;
  recents: RecentProject[];
  homeError: string | null;
  lastImport: ImportResult | null;
  busy: string | null;

  /* Project */
  project: Project | null;
  saveState: SaveState;
  canUndo: boolean;
  canRedo: boolean;
  toast: Toast | null;

  /* Selection (linked across media list, timeline, viewer, properties, agent) */
  selectedClipIds: Id[];
  selectedAssetId: Id | null;

  /* Playback */
  playTarget: "timeline" | "source";
  frame: Frames;
  playing: boolean;
  source: SourcePreview | null;
  expanded: boolean;

  /* Timeline view */
  zoom: number; // 1 = fit whole cut
  snapping: boolean;

  /* Panels */
  railTool: RailTool;

  /* Agent */
  connection: AgentConnection | null;
  chats: Chat[];
  activeChatId: Id | null;
  modelId: string | null;
  effort: string | null;
  /**
   * "Pick on timeline" in progress for a chat. While set, clicking a clip or
   * dragging the ruler creates a reference instead of selecting or seeking.
   */
  picking: { chatId: Id } | null;
  /**
   * How the last pick ended, so the composer can say so. "duplicate" means the
   * target was already attached and nothing was added. `n` increases per pick.
   */
  lastPick: { n: number; chatId: Id; outcome: "added" | "duplicate" | "cancelled"; target?: ContextReference["target"] } | null;
}

export interface EditorActions {
  setTheme(theme: Theme): void;
  loadHome(): Promise<void>;
  goHome(): void;
  openProject(id: Id): Promise<void>;
  createProject(name: string, folder: string): Promise<void>;
  createFromFiles(files: File[]): Promise<void>;
  removeRecent(id: Id): Promise<void>;
  undoRemoveRecent(recent: RecentProject): Promise<void>;
  importFiles(files: File[]): Promise<ImportResult | null>;
  /** Desktop app: native Import dialog. Null when cancelled or there's no dialog. */
  pickAndImport(): Promise<ImportResult | null>;
  /** Whether Import opens the native file dialog (desktop app) instead of a file input. */
  nativeImport(): boolean;

  /** Desktop app: import files dropped from the OS, by path. Null when no project is open. */
  importDroppedPaths(paths: string[]): Promise<ImportResult | null>;

  /**
   * Edits, undo and redo run one at a time in the order asked, each from the
   * state the one before left, so the engine never sees a stale revision.
   */
  edit(op: EditOp, label: string): Promise<void>;
  /**
   * Place Media items on the timeline from `start` on `target` (a track id,
   * "new" for a new row, undefined for the default row) as one undoable edit,
   * planned when its turn comes against the sequence as it is then. A refusal
   * is a toast that says why. Resolves to the new clip ids, or null.
   */
  placeAssets(assetIds: Id[], start: Frames, target?: Id | "new"): Promise<Id[] | null>;
  /** Files dropped from the OS on the timeline: import them, then place what was imported like placeAssets. */
  dropFilesOnTimeline(paths: string[], start: Frames, target?: Id | "new"): Promise<Id[] | null>;
  /** Null when the connected client can do this; otherwise why not (shown on the unavailable control). */
  unsupported(cap: Capability): string | null;
  /** Resolves true when a step was undone. */
  undo(): Promise<boolean>;
  redo(): Promise<boolean>;
  dismissToast(): void;
  /** A plain notice that is not an edit (e.g. why a drop or move was refused). */
  notify(text: string): void;

  selectClips(ids: Id[], additive?: boolean): void;
  selectAsset(id: Id | null): void;

  seek(frame: Frames): void;
  step(frames: number): void;
  setPlaying(playing: boolean): void;
  togglePlay(): void;
  previewSource(assetId: Id): void;
  setSource(patch: Partial<SourcePreview>): void;
  backToTimeline(): void;
  setExpanded(expanded: boolean): void;

  setZoom(zoom: number): void;
  toggleSnapping(): void;

  setRailTool(tool: RailTool): void;
  /** Shim over the layout store: focusPanel(tab). */
  setDockTab(tab: DockTab): void;

  newChat(): void;
  switchChat(id: Id): void;
  renameChat(id: Id, title: string): void;
  setDraft(text: string): void;
  addReference(ref: ContextReference): void;
  removeReference(refId: Id): void;
  setModel(id: string): void;
  setEffort(effort: string): void;
  send(): Promise<void>;
  startPick(): void;
  /** Esc: leaves selection, transport and the draft untouched. */
  cancelPick(): void;
  /** Adds the picked target to the chat that started picking, then ends picking. */
  completePick(target: ContextReference["target"]): void;
}

export type EditorStore = EditorState & EditorActions;

let ids = 0;
const uid = (p: string) => `${p}-${(ids++).toString(36)}-${Date.now().toString(36)}`;

function blankChat(n: number): Chat {
  return { id: uid("chat"), title: n === 1 ? "New chat" : `New chat ${n}`, createdAt: Date.now(), messages: [], draft: "", draftReferences: [] };
}

export function createEditorStore(client: TomadaClient, initial: Partial<EditorState> = {}): StoreApi<EditorStore> {
  return createStore<EditorStore>()((set, get) => {
    let toastId = 0;
    /**
     * Bumped whenever a project is entered. Async results started under an
     * older session (another project, or the same one reopened) are dropped so
     * they can't land in whatever is open when they finish.
     */
    let session = 0;
    const sameSession = (s: number, projectId: Id) => s === session && get().project?.id === projectId;
    /** Add imported media to the project, if it's still the one open (even if reopened meanwhile). */
    const mergeImport = (projectId: Id, result: ImportResult): ImportResult => {
      set((s) => {
        if (s.project?.id !== projectId) return {};
        const have = new Set(s.project.media.map((m) => m.id));
        return { project: { ...s.project, media: [...s.project.media, ...result.imported.filter((m) => !have.has(m.id))] }, lastImport: result };
      });
      return result;
    };
    /** Replace the sequence and reconcile everything that points into it. */
    const applyResult = (r: EditResult, extra: Partial<EditorState> = {}) =>
      set((s) => {
        const live = new Set(r.sequence.clips.map((c) => c.id));
        const end = sequenceDuration(r.sequence);
        return {
          project: s.project ? { ...s.project, sequence: r.sequence } : s.project,
          selectedClipIds: s.selectedClipIds.filter((id) => live.has(id)),
          frame: Math.min(s.frame, end),
          canUndo: r.canUndo,
          canRedo: r.canRedo,
          ...extra,
        };
      });
    const duration = () => {
      const p = get().project;
      return p ? sequenceDuration(p.sequence) : 0;
    };
    const updateChat = (fn: (c: Chat) => Chat) =>
      set((s) => ({ chats: s.chats.map((c) => (c.id === s.activeChatId ? fn(c) : c)) }));

    /**
     * An edit or history step the client refused. A stale revision means the
     * project changed elsewhere (another client, an agent): show the latest
     * version rather than guess. Anything else is said as the client said it.
     */
    const failed = async (projectId: Id, e: unknown) => {
      const err = e as { code?: string; message?: string };
      if (err.code === "stale_revision") {
        try {
          const [fresh, history] = await Promise.all([client.openProject(projectId), client.historyState(projectId)]);
          if (get().project?.id !== projectId) return;
          set((s) => ({ project: s.project ? { ...s.project, media: fresh.media } : s.project }));
          applyResult({ sequence: fresh.sequence, ...history }, {});
        } catch {
          /* keep what is shown; the message below still applies */
        }
        set({ toast: { id: ++toastId, text: "This project changed elsewhere. Showing the latest version; your change wasn't applied.", undoable: false } });
        return;
      }
      set({ toast: { id: ++toastId, text: err.message || "That didn't work.", undoable: false } });
    };

    const runEdit = async (op: EditOp, label: string): Promise<void> => {
      const p = get().project;
      // Picking is never an edit; ignore stray edit requests until it ends.
      if (!p || get().picking) return;
      // Never pretend: an edit this client can't do is refused with its reason.
      const why = (op.type === "batch" ? op.ops : [op]).map((o) => client.unsupported(o.type)).find((r) => r !== null);
      if (why) {
        set({ toast: { id: ++toastId, text: why, undoable: false } });
        return;
      }
      const mine = session;
      let r: EditResult;
      try {
        r = await client.applyEdit(p.id, op);
      } catch (e) {
        if (sameSession(mine, p.id)) await failed(p.id, e);
        return;
      }
      if (!sameSession(mine, p.id)) return;
      if (r.changed === false) {
        set({ toast: { id: ++toastId, text: "Nothing to change there", undoable: false } });
        return;
      }
      applyResult(r, {
        // The engine commits each edit to the project file before answering.
        saveState: client.mode === "demo" ? { kind: "unsaved" } : { kind: "saved", at: Date.now() },
        toast: { id: ++toastId, text: label, undoable: true },
      });
    };
    const runUndo = async (): Promise<boolean> => {
      const p = get().project;
      if (!p || get().picking) return false;
      const mine = session;
      let r: EditResult | null;
      try {
        r = await client.undo(p.id);
      } catch (e) {
        if (sameSession(mine, p.id)) await failed(p.id, e);
        return false;
      }
      if (!sameSession(mine, p.id)) return false;
      if (!r) {
        set({ canUndo: false });
        return false;
      }
      applyResult(r, { toast: { id: ++toastId, text: "Undone", undoable: false } });
      return true;
    };
    const runRedo = async (): Promise<boolean> => {
      const p = get().project;
      if (!p || get().picking) return false;
      if (client.unsupported("redo")) return false;
      const mine = session;
      let r: EditResult | null;
      try {
        r = await client.redo(p.id);
      } catch (e) {
        if (sameSession(mine, p.id)) await failed(p.id, e);
        return false;
      }
      if (!sameSession(mine, p.id)) return false;
      if (!r) {
        set({ canRedo: false });
        return false;
      }
      applyResult(r);
      return true;
    };
    const runPlace = async (assetIds: Id[], start: Frames, target?: Id | "new"): Promise<Id[] | null> => {
      const p = get().project;
      if (!p || get().picking) return null;
      const assets = assetIds.map((id) => p.media.find((m) => m.id === id)).filter((m) => m !== undefined);
      if (assets.length === 0) {
        get().notify("That media item is no longer in this project.");
        return null;
      }
      const plan = placeAssetsOps(p.sequence, assets, start, target);
      if (!plan.ok) {
        get().notify(plan.reason);
        return null;
      }
      const what = assets.length === 1 ? assets[0]!.name : `${assets.length} clips`;
      const before = p.sequence;
      await runEdit(plan.op, `Added ${what} at ${formatCompact(start, p.sequence.fps)}`);
      const after = get().project?.sequence;
      if (!after || after === before || get().project?.id !== p.id) return null;
      // The engine may rename clip ids, so select what is new rather than the planned ids.
      const old = new Set(before.clips.map((c) => c.id));
      const added = after.clips.filter((c) => !old.has(c.id)).map((c) => c.id);
      get().selectClips(added);
      return added;
    };
    /** The tail of the edit queue. Each step handles its own failures, so the chain never rejects. */
    let queue: Promise<unknown> = Promise.resolve();
    const serial = <T,>(step: () => Promise<T>): Promise<T> => {
      const run = queue.then(step);
      queue = run.catch(() => {});
      return run;
    };

    const enterProject = async (project: Project, lastImport: ImportResult | null = null) => {
      const mine = ++session;
      const [connection, history] = await Promise.all([client.agentConnection(), client.historyState(project.id)]);
      if (mine !== session) return;
      const model = connection.models[0];
      const chat = blankChat(1);
      set({
        screen: "editor",
        project,
        saveState: client.mode === "demo" ? { kind: "unsaved" } : { kind: "saved", at: project.modifiedAt },
        canUndo: history.canUndo,
        canRedo: history.canRedo,
        selectedClipIds: [],
        selectedAssetId: null,
        playTarget: "timeline",
        frame: 0,
        playing: false,
        source: null,
        expanded: false,
        zoom: 1,
        connection,
        chats: [chat],
        activeChatId: chat.id,
        modelId: model?.id ?? null,
        effort: model?.defaultEffort ?? null,
        homeError: null,
        picking: null,
        // Set with the screen change so the Media panel sees it on its first render; never carried into another project.
        lastImport,
        // Rejections are listed in the Media panel, so make sure it's the one showing.
        ...(lastImport && lastImport.rejected.length > 0 ? { railTool: "media" as const } : {}),
      });
      if (lastImport && lastImport.rejected.length > 0) useLayout.getState().focusPanel("media");
    };

    return {
      client,
      screen: "home",
      theme: "system",
      recents: [],
      homeError: null,
      lastImport: null,
      busy: null,
      project: null,
      saveState: { kind: "unsaved" },
      canUndo: false,
      canRedo: false,
      toast: null,
      selectedClipIds: [],
      selectedAssetId: null,
      playTarget: "timeline",
      frame: 0,
      playing: false,
      source: null,
      expanded: false,
      zoom: 1,
      snapping: true,
      railTool: "media",
      connection: null,
      chats: [],
      activeChatId: null,
      modelId: null,
      effort: null,
      picking: null,
      lastPick: null,
      ...initial,

      setTheme: (theme) => set({ theme }),

      loadHome: async () => set({ recents: await client.listRecents() }),
      goHome: () => {
        set({ screen: "home", playing: false });
        void get().loadHome();
      },
      openProject: async (id) => {
        set({ busy: "Opening project…", homeError: null });
        try {
          await enterProject(await client.openProject(id));
        } catch (e) {
          set({ homeError: (e as Error).message });
        } finally {
          set({ busy: null });
        }
      },
      createProject: async (name, folder) => {
        // Errors propagate so the dialog can show them inline and keep the input.
        await enterProject(await client.createProject({ name, folder }));
      },
      createFromFiles: async (files) => {
        set({ busy: `Importing ${files.length} ${files.length === 1 ? "file" : "files"}…`, homeError: null });
        const mine = session;
        try {
          const { project, result } = await client.createProjectFromFiles(files);
          // Another project was opened while these files were importing: keep it, don't jump away.
          // The new project stays in Recent for later.
          if (mine !== session) return;
          await enterProject(project, result);
          const firstVideo = result.imported.find((a) => a.kind === "video");
          // Several files: cue the first video as Source and keep the timeline empty.
          if (files.length > 1 && firstVideo) get().previewSource(firstVideo.id);
        } catch (e) {
          set({ homeError: (e as Error).message });
        } finally {
          set({ busy: null });
        }
      },
      removeRecent: async (id) => {
        await client.removeRecent(id);
        set({ recents: await client.listRecents() });
      },
      undoRemoveRecent: async (recent) => {
        await client.restoreRecent(recent);
        set({ recents: await client.listRecents() });
      },
      importFiles: async (files) => {
        const p = get().project;
        if (!p) return null;
        return mergeImport(p.id, await client.importFiles(p.id, files));
      },
      nativeImport: () => client.pickAndImport !== undefined,
      importDroppedPaths: async (paths) => {
        const p = get().project;
        if (!p) return null;
        if (!client.importDroppedPaths) {
          const reason = "Dropped files can only be imported in the desktop app.";
          return mergeImport(p.id, { imported: [], rejected: paths.map((path) => ({ name: path.split(/[\\/]/).pop() || path, reason })) });
        }
        try {
          return mergeImport(p.id, await client.importDroppedPaths(p.id, paths));
        } catch (e) {
          return mergeImport(p.id, { imported: [], rejected: [{ name: "Import", reason: (e as Error).message }] });
        }
      },
      pickAndImport: async () => {
        const p = get().project;
        if (!p || !client.pickAndImport) return null;
        const result = await client.pickAndImport(p.id);
        return result && mergeImport(p.id, result);
      },

      edit: (op, label) => serial(() => runEdit(op, label)),
      placeAssets: (assetIds, start, target) => serial(() => runPlace(assetIds, start, target)),
      dropFilesOnTimeline: async (paths, start, target) => {
        const p = get().project;
        if (!p) return null;
        const result = await get().importDroppedPaths(paths);
        if (!result || get().project?.id !== p.id) return null;
        if (result.imported.length === 0) {
          // The Media panel lists every refusal; say the gist where the drop happened.
          const first = result.rejected[0];
          get().notify(first ? `Nothing placed: ${first.name} wasn't imported. ${first.reason}` : "Nothing placed: no files were imported.");
          return null;
        }
        // Importing the same bytes twice gives one asset: place it once, in dropped order.
        const ids = [...new Set(result.imported.map((a) => a.id))];
        return get().placeAssets(ids, start, target);
      },
      undo: () => serial(runUndo),
      redo: () => serial(runRedo),
      dismissToast: () => set({ toast: null }),
      unsupported: (cap) => client.unsupported(cap),
      notify: (text) => set({ toast: { id: ++toastId, text, undoable: false } }),

      selectClips: (clipIds, additive = false) =>
        set((s) => ({
          selectedClipIds: additive ? Array.from(new Set([...s.selectedClipIds, ...clipIds])) : clipIds,
          selectedAssetId: clipIds.length ? (s.project?.sequence.clips.find((c) => c.id === clipIds[0])?.assetId ?? null) : s.selectedAssetId,
        })),
      selectAsset: (id) => set({ selectedAssetId: id }),

      seek: (frame) => {
        const s = get();
        if (s.picking) return;
        if (s.playTarget === "source" && s.source) {
          const asset = s.project?.media.find((m) => m.id === s.source?.assetId);
          set({ source: { ...s.source, frame: clampFrame(frame, 0, Math.max(0, (asset?.duration ?? 1) - 1)) } });
        } else set({ frame: clampFrame(frame, 0, Math.max(0, duration())) });
      },
      step: (n) => {
        const s = get();
        if (s.picking) return;
        set({ playing: false });
        s.seek((s.playTarget === "source" && s.source ? s.source.frame : s.frame) + n);
      },
      // Picking freezes transport: nothing may start playback until it ends.
      setPlaying: (playing) => set((s) => (playing && s.picking ? {} : { playing })),
      togglePlay: () => set((s) => (s.picking ? {} : { playing: !s.playing })),
      previewSource: (assetId) =>
        set((s) => ({
          playTarget: "source",
          playing: false,
          selectedAssetId: assetId,
          source: s.source?.assetId === assetId ? s.source : { assetId, frame: 0, markIn: null, markOut: null },
        })),
      setSource: (patch) => set((s) => (s.source ? { source: { ...s.source, ...patch } } : {})),
      // Returning restores the existing edit position; nothing is inserted.
      backToTimeline: () => set({ playTarget: "timeline", playing: false }),
      setExpanded: (expanded) => set({ expanded }),

      setZoom: (zoom) => set({ zoom: Math.min(Math.max(zoom, 1), 64) }),
      toggleSnapping: () => set((s) => ({ snapping: !s.snapping })),

      setRailTool: (railTool) => set({ railTool }),
      setDockTab: (tab) => useLayout.getState().focusPanel(tab),

      newChat: () => {
        const chat = blankChat(get().chats.length + 1);
        set((s) => ({ chats: [chat, ...s.chats], activeChatId: chat.id, picking: null }));
        useLayout.getState().focusPanel("agent");
      },
      switchChat: (id) => set({ activeChatId: id, picking: null }),
      renameChat: (id, title) => set((s) => ({ chats: s.chats.map((c) => (c.id === id ? { ...c, title } : c)) })),
      setDraft: (text) => updateChat((c) => ({ ...c, draft: text })),
      addReference: (ref) =>
        updateChat((c) =>
          c.draftReferences.some((r) => JSON.stringify(r.target) === JSON.stringify(ref.target)) ? c : { ...c, draftReferences: [...c.draftReferences, ref] },
        ),
      removeReference: (refId) => updateChat((c) => ({ ...c, draftReferences: c.draftReferences.filter((r) => r.id !== refId) })),
      setModel: (id) => {
        const model = get().connection?.models.find((m) => m.id === id);
        if (!model) return;
        const effort = get().effort;
        set({ modelId: id, effort: model.efforts.length ? (effort && model.efforts.includes(effort) ? effort : (model.defaultEffort ?? model.efforts[0] ?? null)) : null });
      },
      setEffort: (effort) => set({ effort }),
      startPick: () => {
        if (!get().activeChatId) return;
        set((s) => ({ picking: { chatId: s.activeChatId! }, playing: false }));
        useLayout.getState().focusPanel("agent");
      },
      cancelPick: () =>
        set((s) =>
          s.picking ? { picking: null, lastPick: { n: (s.lastPick?.n ?? 0) + 1, chatId: s.picking.chatId, outcome: "cancelled" } } : {},
        ),
      completePick: (target) =>
        set((s) => {
          if (!s.picking) return {};
          const chatId = s.picking.chatId;
          const chat = s.chats.find((c) => c.id === chatId);
          const duplicate = chat?.draftReferences.some((r) => JSON.stringify(r.target) === JSON.stringify(target)) ?? false;
          const ref: ContextReference = { id: uid("ref"), target };
          return {
            picking: null,
            lastPick: { n: (s.lastPick?.n ?? 0) + 1, chatId, outcome: duplicate ? "duplicate" : "added", target },
            chats: duplicate ? s.chats : s.chats.map((c) => (c.id === chatId ? { ...c, draftReferences: [...c.draftReferences, ref] } : c)),
          };
        }),
      send: async () => {
        const s = get();
        const chat = s.chats.find((c) => c.id === s.activeChatId);
        if (!s.project || !chat || (!chat.draft.trim() && chat.draftReferences.length === 0) || !s.modelId) return;
        // References are frozen at send time so later selection changes can't retarget the request.
        const message = {
          id: uid("msg"),
          role: "user" as const,
          // Removing an @token can leave doubled spaces; keep line breaks.
          text: chat.draft.replace(/[ \t]{2,}/g, " ").trim(),
          at: Date.now(),
          references: structuredClone(chat.draftReferences),
        };
        updateChat((c) => ({
          ...c,
          title: c.messages.length === 0 && message.text ? message.text.slice(0, 48) : c.title,
          messages: [...c.messages, message],
          draft: "",
          draftReferences: [],
        }));
        const result = await client.sendAgentMessage(s.project.id, chat.id, message, { id: s.modelId, ...(s.effort ? { effort: s.effort } : {}) });
        set((st) => ({
          chats: st.chats.map((c) =>
            c.id !== chat.id
              ? c
              : {
                  ...c,
                  messages: [
                    ...c.messages.map((m) => (m.id === message.id ? { ...m, delivery: result.delivered ? ("sent" as const) : ("not-sent" as const) } : m)),
                    ...(result.reply ? [result.reply] : []),
                    ...(!result.delivered && result.reason ? [{ id: uid("msg"), role: "system" as const, text: result.reason, at: Date.now(), references: [] }] : []),
                  ],
                },
          ),
        }));
      },
    };
  });
}

export const StoreContext = createContext<StoreApi<EditorStore> | null>(null);

export function useEditor<T>(selector: (s: EditorStore) => T): T {
  const store = useContext(StoreContext);
  if (!store) throw new Error("StoreContext missing");
  return useStore(store, selector);
}

export function useEditorApi(): StoreApi<EditorStore> {
  const store = useContext(StoreContext);
  if (!store) throw new Error("StoreContext missing");
  return store;
}

/* Derived selectors shared by features. */
export const selectDuration = (s: EditorState): Frames => (s.project ? sequenceDuration(s.project.sequence) : 0);
export const selectActiveChat = (s: EditorState): Chat | undefined => s.chats.find((c) => c.id === s.activeChatId);
export const selectUsedAssetIds = (s: EditorState): Set<Id> => new Set(s.project?.sequence.clips.map((c) => c.assetId) ?? []);

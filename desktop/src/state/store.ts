import { createContext, useContext } from "react";
import { createStore, useStore, type StoreApi } from "zustand";
import type { TomadaClient } from "../adapter/client";
import type { Capability, EditResult, ImportResult } from "../adapter/client";
import { ImportQueue, LIMITS, type ImportEvent, type ImportSource, type ImportTile } from "../adapter/importQueue";
import { afterPaint, now, record, span } from "../app/perf";
import { clampFrame } from "../domain/time";
import { sequenceDuration, type EditOp } from "../domain/edits";
import { useLayout } from "../app/layout/store";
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
export type DockTab = "agent" | "properties";
export type RailTool = "media" | "audio" | "text" | "effects" | "more";

/** The right column's open/collapsed state is per-user layout (app/layout), not project state. */
const openDock = () => useLayout.getState().setCollapsed("right", false);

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
  /** Files being imported in the background, and failed ones, for every project (filter by projectId). */
  importTiles: ImportTile[];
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
  dockTab: DockTab;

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
  /**
   * Background import into the open project: a tile per file at once, the work
   * in parallel behind it (`adapter/importQueue.ts`). Returns the tile keys.
   */
  enqueueFiles(files: File[]): string[];
  /** Desktop app: native dialog, then background import. Resolves with the tile keys (empty when cancelled). */
  pickAndEnqueue(): Promise<string[]>;
  retryImport(key: string): void;
  dismissImport(key: string): void;
  /** Ready, failed and batch events from background imports; the hook for thumbnails and notices. Returns unsubscribe. */
  onImportEvent(fn: (e: ImportEvent) => void): () => void;

  edit(op: EditOp, label: string): Promise<void>;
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
    /** Background imports (clients that import one file at a time). */
    const queue = client.importOne ? new ImportQueue(client.importOne, LIMITS[client.mode]) : null;
    queue?.onChange(() => set({ importTiles: queue.tiles() }));
    queue?.subscribe((e) => {
      if (e.type !== "ready") return;
      set((s) => {
        if (s.project?.id !== e.projectId || s.project.media.some((m) => m.id === e.asset.id)) return {};
        return { project: { ...s.project, media: [...s.project.media, e.asset] } };
      });
    });
    let homeShown = false;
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
      if (lastImport && lastImport.rejected.length > 0) useLayout.getState().setCollapsed("left", false);
    };

    return {
      client,
      screen: "home",
      theme: "system",
      recents: [],
      homeError: null,
      lastImport: null,
      importTiles: [],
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
      dockTab: "agent",
      connection: null,
      chats: [],
      activeChatId: null,
      modelId: null,
      effort: null,
      picking: null,
      lastPick: null,
      ...initial,

      setTheme: (theme) => set({ theme }),

      loadHome: async () => {
        set({ recents: await client.listRecents() });
        // Cold start: from page start (time 0) to the first Home with its recents painted.
        if (!homeShown) {
          homeShown = true;
          afterPaint(() => record("startup.home", 0, now(), client.mode));
        }
      },
      goHome: () => {
        set({ screen: "home", playing: false });
        void get().loadHome();
      },
      openProject: async (id) => {
        set({ busy: "Opening project…", homeError: null });
        const done = span("project.open");
        try {
          await enterProject(await client.openProject(id));
          const p = get().project;
          afterPaint(() => done(p ? `${p.media.length} media, ${p.sequence.clips.length} clips` : undefined));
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
      nativeImport: () => client.pickAndImport !== undefined || client.pickImportPaths !== undefined,
      enqueueFiles: (files) => {
        const p = get().project;
        if (!p || !queue) return [];
        return queue.enqueue(p.id, files.map((file): ImportSource => ({ name: file.name, file })));
      },
      pickAndEnqueue: async () => {
        const p = get().project;
        if (!p || !queue || !client.pickImportPaths) return [];
        const paths = await client.pickImportPaths();
        const base = (path: string) => path.split(/[\\/]/).pop() || path;
        return queue.enqueue(p.id, paths.map((path): ImportSource => ({ name: base(path), path })));
      },
      retryImport: (key) => queue?.retry(key),
      dismissImport: (key) => queue?.dismiss(key),
      onImportEvent: (fn) => queue?.subscribe(fn) ?? (() => {}),
      pickAndImport: async () => {
        const p = get().project;
        if (!p || !client.pickAndImport) return null;
        const result = await client.pickAndImport(p.id);
        return result && mergeImport(p.id, result);
      },

      edit: async (op, label) => {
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
      },
      undo: async () => {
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
      },
      redo: async () => {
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
      },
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
      setDockTab: (dockTab) => {
        set({ dockTab });
        openDock();
      },

      newChat: () => {
        const chat = blankChat(get().chats.length + 1);
        set((s) => ({ chats: [chat, ...s.chats], activeChatId: chat.id, dockTab: "agent", picking: null }));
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
        set((s) => ({ picking: { chatId: s.activeChatId! }, playing: false, dockTab: "agent" }));
        openDock();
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

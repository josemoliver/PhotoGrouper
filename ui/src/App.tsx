import {
  DndContext,
  DragOverlay,
  PointerSensor,
  pointerWithin,
  useSensor,
  useSensors,
  type DragEndEvent,
} from "@dnd-kit/core";
import { Button, Link } from "@fluentui/react-components";
import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useRef, useState } from "react";
import {
  api,
  type DeletePreview,
  type Duplicates,
  type Edit,
  type Naming,
  type Operation,
  type Outcome,
  type Plan,
  type View,
} from "./api";
import { DeleteDialog } from "./Delete";
import { DuplicatesDialog } from "./Duplicates";
import { HomeMapDialog } from "./HomeMap";
import { HistoryDialog, OutcomeDialog, PendingBanner, PlanDialog } from "./Organize";
import { Grid } from "./Grid";
import { GroupHeader, SIZES } from "./GroupHeader";
import { GroupMenu, PhotoMenu } from "./PhotoMenu";
import { Preview } from "./Preview";
import { isTray, mediaCount, nextToReview, noSelection, select, toggleAll, type Selection } from "./model";
import { SelectionBar } from "./SelectionBar";
import { Sidebar } from "./Sidebar";
import { TopBar } from "./TopBar";
import { OpenDialog, Welcome, Working } from "./Welcome";

export function App() {
  const [view, setView] = useState<View | null>(null);
  // The heading of the progress screen while something long is running.
  const [busy, setBusy] = useState<string | null>(null);
  const [plan, setPlan] = useState<Plan | null>(null);
  const [outcome, setOutcome] = useState<Outcome | null>(null);
  const [verb, setVerb] = useState("moved");
  const [deletion, setDeletion] = useState<
    (DeletePreview & { permanent: boolean; ids: number[] }) | null
  >(null);
  const [duplicates, setDuplicates] = useState<Duplicates | null>(null);
  const [showHomeMap, setShowHomeMap] = useState(false);
  const [operations, setOperations] = useState<Operation[] | null>(null);
  const [progress, setProgress] = useState({ done: 0, total: 0 });
  const [error, setError] = useState<string | null>(null);
  const [includeSubfolders, setIncludeSubfolders] = useState(true);
  const [askingToOpen, setAskingToOpen] = useState(false);
  const [currentId, setCurrentId] = useState<number | null>(null);
  const [marked, setMarked] = useState<ReadonlySet<number>>(new Set());
  const [selection, setSelection] = useState<Selection>(noSelection);
  const [preview, setPreview] = useState<number | null>(null);
  const [dragging, setDragging] = useState<number[]>([]);
  const [menu, setMenu] = useState<{ id: number; x: number; y: number } | null>(null);
  const [groupMenu, setGroupMenu] = useState<{ id: number; x: number; y: number } | null>(null);
  const columns = useRef(4);
  const nameInput = useRef<HTMLInputElement>(null);
  const moveButton = useRef<HTMLButtonElement>(null);
  const [size, setSize] = useState(SIZES[1]!.px);
  const sensors = useSensors(useSensor(PointerSensor, { activationConstraint: { distance: 6 } }));

  // Keep the same group on screen across changes; groups are renumbered when
  // recomputed, so fall back to the one holding the focused or first photo.
  const current =
    view?.groups.find((g) => g.id === currentId) ??
    view?.groups.find((g) => g.photos.some((p) => p.id === selection.focus)) ??
    view?.groups[0] ??
    null;
  const order = current?.photos.map((p) => p.id) ?? [];
  const chosen = order.filter((id) => selection.ids.has(id));

  const run = useCallback(async (work: () => Promise<View | null>, scanning = false) => {
    setError(null);
    if (scanning) {
      setProgress({ done: 0, total: 0 });
      setBusy("Reading photos");
    }
    try {
      const next = await work();
      if (next) setView(next);
      return next;
    } catch (e) {
      setError(String(e));
      return null;
    } finally {
      if (scanning) setBusy(null);
    }
  }, []);

  useEffect(() => {
    const unlisten = listen<{ done: number; total: number }>("scan-progress", (e) =>
      setProgress(e.payload),
    );
    void run(api.openLaunchFolder, true);
    return () => void unlisten.then((stop) => stop());
  }, [run]);

  const open = async () => {
    setAskingToOpen(false);
    const next = await run(() => api.chooseFolder(includeSubfolders), true);
    if (next) {
      setSelection(noSelection);
      setMarked(new Set());
      setCurrentId(null);
    }
  };

  /** Photos are renumbered when a folder is read again, so this finds the group
   * on screen by one of its photos, skipping those in `gone`. */
  const sameGroup = (gone: number[] = []) => {
    const stays = current?.photos.find((p) => !gone.includes(p.id));
    return (next: View) =>
      next.groups.find((g) =>
        g.photos.some(
          (p) => p.name === stays?.name && p.date === stays.date && p.time === stays.time,
        ),
      )?.id ?? null;
  };
  const rescan = async () => {
    const stayOn = sameGroup();
    const next = await run(api.rescan, true);
    if (next) {
      setSelection(noSelection);
      setMarked(new Set());
      setCurrentId(stayOn(next));
    }
  };

  const showPreview = async () => {
    setError(null);
    try {
      setPlan(await api.buildPlan());
    } catch (e) {
      setPlan(null);
      setError(String(e));
    }
  };
  const rename = async (naming: Naming) => {
    if (await run(() => api.apply({ type: "naming", naming }))) await showPreview();
  };
  const changeDestination = async (change: () => Promise<View | null>) => {
    if (await run(change)) await showPreview();
  };
  /** Runs a task that moves files, then shows what happened. */
  const organize = async (
    heading: string,
    task: () => Promise<Outcome>,
    done = "moved",
    stayOn?: (view: View) => number | null,
  ) => {
    setVerb(done);
    setPlan(null);
    setOperations(null);
    setError(null);
    setProgress({ done: 0, total: 0 });
    setBusy(heading);
    try {
      const result = await task();
      setView(result.view);
      setSelection(noSelection);
      setMarked(new Set());
      setCurrentId(stayOn?.(result.view) ?? null);
      setOutcome(result);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  };
  const askDelete = async (permanent: boolean, ids: number[] = chosen) => {
    if (ids.length === 0) return;
    setError(null);
    try {
      setDeletion({ ...(await api.deletePreview(ids)), permanent, ids });
    } catch (e) {
      setError(String(e));
    }
  };
  const deleteNow = (id: number, permanent: boolean, ids: number[]) => {
    setDeletion(null);
    setPreview(null);
    void organize(
      "Deleting",
      () => api.deleteFiles(id, permanent),
      permanent ? "permanently deleted" : "moved to the Recycle Bin",
      sameGroup(ids),
    );
  };
  const findDuplicates = async () => {
    setError(null);
    setProgress({ done: 0, total: 0 });
    setBusy("Comparing files");
    try {
      setDuplicates(await api.findDuplicates());
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  };
  const showHistory = async () => {
    try {
      setOperations(await api.history());
    } catch (e) {
      setError(String(e));
    }
  };

  const edit = (change: Edit) => {
    setMarked(new Set());
    void run(() => api.apply(change));
  };

  const setReady = useCallback(
    (group: number, ready: boolean) => {
      void run(() => api.apply({ type: "setReady", group, ready }));
    },
    [run],
  );
  const show = (id: number) => {
    setMarked(new Set());
    setSelection(noSelection);
    setCurrentId(id);
  };
  /** Marks the group on screen ready and goes on to the next one to review. */
  const readyNext = () => {
    if (!view || !current || isTray(current)) return;
    const next = nextToReview(view.groups, current.id);
    setReady(current.id, true);
    show(next?.id ?? current.id);
  };

  const pickGroup = useCallback((id: number, additive: boolean) => {
    if (additive) {
      setMarked((old) => {
        const next = new Set(old);
        if (!next.delete(id)) next.add(id);
        return next;
      });
    } else {
      setMarked(new Set());
      setSelection(noSelection);
      setCurrentId(id);
    }
  }, []);

  const orderRef = useRef(order);
  orderRef.current = order;
  const onSelect = useCallback(
    (id: number, mode: "replace" | "toggle" | "range") => {
      setCurrentId(current?.id ?? null);
      setSelection((s) => select(s, orderRef.current, id, mode));
    },
    [current?.id],
  );
  const onSelectDay = useCallback(
    (ids: number[]) => {
      setCurrentId(current?.id ?? null);
      setSelection((s) => toggleAll(s, ids));
    },
    [current?.id],
  );
  // As in Explorer: right-clicking outside the selection moves it to that photo.
  const onMenu = useCallback(
    (id: number, x: number, y: number) => {
      setCurrentId(current?.id ?? null);
      setSelection((s) => (s.ids.has(id) ? s : select(s, orderRef.current, id, "replace")));
      setMenu({ id, x, y });
    },
    [current?.id],
  );
  const closeMenu = () => {
    const id = menu?.id;
    setMenu(null);
    requestAnimationFrame(() =>
      document.querySelector<HTMLElement>(`[data-photo="${id}"]`)?.focus(),
    );
  };
  const onColumns = useCallback((n: number) => void (columns.current = n), []);

  // The group on screen counts as selected once another is Ctrl+clicked. Trays
  // cannot be merged. In sidebar order, so the first is the one that survives.
  const mergeIds =
    view && current && marked.size > 0
      ? view.groups
          .filter((g) => !isTray(g) && (g.id === current.id || marked.has(g.id)))
          .map((g) => g.id)
      : [];
  const canMerge = mergeIds.length > 1;
  const canSplit = current && !isTray(current) && chosen.length === 1 && chosen[0] !== order[0];
  const allExcluded =
    chosen.length > 0 && chosen.every((id) => current?.photos.find((p) => p.id === id)?.excluded);

  const merge = () => {
    if (!canMerge) return;
    // Stay on the merged group rather than falling back to the first one.
    setCurrentId(mergeIds[0]!);
    setSelection(noSelection);
    edit({ type: "merge", groups: mergeIds });
  };
  const onGroupMenu = (id: number, x: number, y: number) => {
    if (canMerge && mergeIds.includes(id)) setGroupMenu({ id, x, y });
  };
  const closeGroupMenu = () => {
    const id = groupMenu?.id;
    setGroupMenu(null);
    requestAnimationFrame(() =>
      document.querySelector<HTMLElement>(`[data-group="${id}"]`)?.focus(),
    );
  };
  const split = () => canSplit && edit({ type: "split", group: current.id, at: chosen[0]! });
  const newGroup = () => chosen.length > 0 && edit({ type: "newGroup", photos: chosen });
  const toggleExclude = () =>
    chosen.length > 0 && edit({ type: "exclude", photos: chosen, excluded: !allExcluded });

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!view || busy || menu || groupMenu || plan || outcome || operations || askingToOpen || deletion || duplicates || showHomeMap) return;
      if (preview !== null) {
        // The arrow keys belong to the player while it has the focus.
        if ((e.target as HTMLElement).tagName === "VIDEO" && e.key !== "Escape") return;
        const at = order.indexOf(preview);
        if (e.key === "Escape") setPreview(null);
        if (e.key === "ArrowLeft") setPreview(order[at - 1] ?? preview);
        if (e.key === "ArrowRight") setPreview(order[at + 1] ?? preview);
        return;
      }
      const target = e.target as HTMLElement;
      // Keys that close the menu must not also act on the grid behind it.
      if (target.closest('[role="menu"]')) return;
      if (target.closest("input, select, textarea")) return;
      const key = e.key.toLowerCase();
      if (key === "f5") {
        e.preventDefault();
        void rescan();
        return;
      }
      if (e.ctrlKey) {
        if (key === "z") void run(() => api.undo(false));
        else if (key === "y") void run(() => api.undo(true));
        else if (key === "m") merge();
        else if (key === "n") newGroup();
        else if (key === "a") setSelection({ ids: new Set(order), anchor: order[0] ?? null, focus: order[0] ?? null });
        else return;
        e.preventDefault();
        return;
      }
      const step = { arrowleft: -1, arrowright: 1, arrowup: -columns.current, arrowdown: columns.current }[key];
      if (step !== undefined && target.closest(".grid")) {
        const from = selection.focus === null ? -1 : order.indexOf(selection.focus);
        const to = order[Math.min(order.length - 1, Math.max(0, from < 0 ? 0 : from + step))];
        if (to !== undefined) onSelect(to, e.shiftKey ? "range" : "replace");
      } else if (key === "delete") void askDelete(e.shiftKey);
      else if (key === "s") split();
      else if (key === "x") toggleExclude();
      else if (key === "m") moveButton.current?.focus();
      else if (key === "r") readyNext();
      else if (key === "f2") nameInput.current?.focus();
      else if (key === "enter" && target.closest(".tile") && selection.focus !== null) setPreview(selection.focus);
      else if (key === "escape") setSelection(noSelection);
      else return;
      e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  const onDragEnd = (e: DragEndEvent) => {
    setDragging([]);
    const to = e.over?.id;
    if (typeof to === "number" && to !== current?.id && dragging.length > 0) {
      edit({ type: "move", photos: dragging, to });
    }
  };

  if (busy) {
    return (
      <Working
        title={busy}
        done={progress.done}
        total={progress.total}
        onCancel={() => void api.cancelScan()}
      />
    );
  }

  if (!view) {
    return (
      <Welcome
        includeSubfolders={includeSubfolders}
        onIncludeSubfolders={setIncludeSubfolders}
        onOpen={() => void open()}
        error={error}
      />
    );
  }

  const groups = view.groups.filter((g) => !isTray(g));
  return (
    <div className="app">
      <TopBar
        view={view}
        groupCount={groups.length}
        readyCount={groups.filter((g) => g.ready).length}
        onOpen={() => setAskingToOpen(true)}
        onRescan={() => void rescan()}
        onUndo={() => void run(() => api.undo(false))}
        onRedo={() => void run(() => api.undo(true))}
        onHistory={() => void showHistory()}
        onDuplicates={() => void findDuplicates()}
        onMove={() => void showPreview()}
      />

      {view.pending && (
        <PendingBanner
          operation={view.pending}
          onResume={() =>
            void organize("Moving photos", () => api.resumeOperation(view.pending!.id))
          }
          onUndo={() => void organize("Putting photos back", () => api.undoOperation(view.pending!.id))}
          onDismiss={() => void organize("Reading photos", () => api.dismissOperation(view.pending!.id))}
        />
      )}
      {view.home.ask && (
        <div className="banner" role="region" aria-label="Home location">
          <span>
            <strong>
              Is home near{" "}
              <Link as="button" title="View on a map and adjust" onClick={() => setShowHomeMap(true)}>
                {view.home.ask.lat.toFixed(3)}, {view.home.ask.lon.toFixed(3)}
              </Link>
              ?
            </strong>{" "}
            You took photos there on {view.home.ask.days} days. This helps tell trips apart from
            everyday outings.
          </span>
          <span className="spacer" />
          <Button appearance="primary" onClick={() => void run(() => api.answerHome(true))}>
            Yes
          </Button>
          <Button onClick={() => void run(() => api.answerHome(false))}>Skip</Button>
        </div>
      )}
      {showHomeMap && view.home.ask && (
        <HomeMapDialog
          suggested={view.home.ask}
          onSet={(place) => {
            setShowHomeMap(false);
            void run(() => api.answerHome(true, place));
          }}
          onClose={() => setShowHomeMap(false)}
        />
      )}
      {(error ?? view.saveError) && (
        <div className="banner error" role="alert">
          {error ?? `Your changes could not be saved: ${view.saveError}`}
        </div>
      )}
      {view.errors.length > 0 && (
        <details className="banner">
          <summary>{view.errors.length} files could not be read</summary>
          <ul>
            {view.errors.map((e) => (
              <li key={e}>{e}</li>
            ))}
          </ul>
        </details>
      )}

      <DndContext
        sensors={sensors}
        collisionDetection={pointerWithin}
        onDragStart={(e) => {
          const id = e.active.data.current?.photo as number;
          setDragging(selection.ids.has(id) ? chosen : [id]);
        }}
        onDragCancel={() => setDragging([])}
        onDragEnd={onDragEnd}
      >
        {current ? (
          <div className="panes">
            <Sidebar
              groups={view.groups}
              generation={view.generation}
              sensitivity={view.sensitivity}
              current={current.id}
              marked={marked}
              mergeCount={mergeIds.length}
              onPick={pickGroup}
              onReady={setReady}
              onSensitivity={(step) => edit({ type: "sensitivity", step })}
              onMerge={merge}
              onMenu={onGroupMenu}
              onClearMarked={() => setMarked(new Set())}
            />
            <section className="content" aria-label="Group">
              <GroupHeader
                group={current}
                nameInput={nameInput}
                size={size}
                onSize={setSize}
                onRename={(name) => edit({ type: "rename", group: current.id, name })}
                onReady={(ready) => setReady(current.id, ready)}
                onReadyNext={readyNext}
                onSelectAll={() => onSelectDay(order.filter((id) => !selection.ids.has(id)))}
              />
              <Grid
                key={current.id}
                photos={current.photos}
                generation={view.generation}
                size={size}
                selection={selection}
                onSelect={onSelect}
                onOpen={setPreview}
                onColumns={onColumns}
                onSelectDay={onSelectDay}
                onMenu={onMenu}
              />
              {chosen.length > 0 && (
                <SelectionBar
                  selected={chosen.length}
                  label={mediaCount(current.photos.filter((p) => selection.ids.has(p.id)))}
                  excluded={allExcluded}
                  canSplit={!!canSplit}
                  targets={groups.filter((g) => g.id !== current.id)}
                  moveButton={moveButton}
                  onPreview={() => setPreview(chosen[0]!)}
                  onSplit={split}
                  onNewGroup={newGroup}
                  onExclude={toggleExclude}
                  onMove={(to) => edit({ type: "move", photos: chosen, to })}
                  onDelete={() => void askDelete(false)}
                  onClear={() => setSelection(noSelection)}
                />
              )}
            </section>
          </div>
        ) : (
          <main className="welcome">No photos were found in this folder.</main>
        )}
        <DragOverlay dropAnimation={null}>
          {dragging.length > 0 && (
            <div className="drag">
              {dragging.length} photo{dragging.length > 1 && "s"}
            </div>
          )}
        </DragOverlay>
      </DndContext>

      {plan && (
        <PlanDialog
          plan={plan}
          folder={view.folder}
          naming={view.naming}
          onNaming={(naming) => void rename(naming)}
          onChooseDestination={() => void changeDestination(api.chooseDestination)}
          onUseOpenedFolder={() => void changeDestination(api.useOpenedFolder)}
          onMove={() => void organize("Moving photos", () => api.executePlan(plan.id))}
          onClose={() => setPlan(null)}
        />
      )}
      {askingToOpen && (
        <OpenDialog
          includeSubfolders={includeSubfolders}
          onIncludeSubfolders={setIncludeSubfolders}
          onOpen={() => void open()}
          onClose={() => setAskingToOpen(false)}
        />
      )}
      {deletion && (
        <DeleteDialog
          preview={deletion}
          permanent={deletion.permanent}
          onDelete={(permanent) => deleteNow(deletion.id, permanent, deletion.ids)}
          onClose={() => setDeletion(null)}
        />
      )}
      {duplicates && (
        <DuplicatesDialog
          found={duplicates}
          generation={view.generation}
          onDelete={(ids) => {
            setDuplicates(null);
            void askDelete(false, ids);
          }}
          onClose={() => setDuplicates(null)}
        />
      )}
      {outcome && (
        <OutcomeDialog outcome={outcome} verb={verb} onClose={() => setOutcome(null)} />
      )}
      {operations && (
        <HistoryDialog
          operations={operations}
          onUndo={(id) => void organize("Putting photos back", () => api.undoOperation(id))}
          onClose={() => setOperations(null)}
        />
      )}

      {groupMenu && (
        <GroupMenu
          x={groupMenu.x}
          y={groupMenu.y}
          count={mergeIds.length}
          onClose={closeGroupMenu}
          onMerge={merge}
        />
      )}

      {menu && current && (
        <PhotoMenu
          x={menu.x}
          y={menu.y}
          selected={chosen.length}
          excluded={allExcluded}
          canSplit={!!canSplit}
          targets={groups.filter((g) => g.id !== current.id)}
          onClose={closeMenu}
          onPreview={() => setPreview(menu.id)}
          onSplit={split}
          onNewGroup={newGroup}
          onExclude={toggleExclude}
          onMove={(to) => edit({ type: "move", photos: chosen, to })}
          onDelete={() => void askDelete(false)}
        />
      )}

      {preview !== null && (
        <Preview
          key={preview}
          photo={current?.photos.find((p) => p.id === preview)}
          generation={view.generation}
          id={preview}
          onClose={() => setPreview(null)}
          onError={setError}
        />
      )}
    </div>
  );
}

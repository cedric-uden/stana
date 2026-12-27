import { Fragment, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import * as api from "./api";
import type { Child, Match, Progress, Suggestion, Summary, Topic, View, Volume } from "./api";
import { ago, bytes, count, dateTime, percent, shortPath } from "./format";
import { showMenu } from "./menu";
import { useMenuBar } from "./menuBar";
import { palettes, type Palette } from "./palette";
import Review, { toggle, toPick, total, type Pick } from "./Review";
import Sunburst from "./Sunburst";
import { commandFor, FILE_MANAGER, KEYS, MAC, SEPARATOR, TRASH, type Command } from "./system";
import Toolbar from "./Toolbar";
import { useCleanup } from "./useCleanup";
import { useSearch } from "./useSearch";

type Screen =
  | { kind: "opening" }
  | { kind: "volumes" }
  | { kind: "scanning"; volume: Volume; progress: Progress }
  | { kind: "result"; summary: Summary; restored: boolean; view: View; trail: Trail };

/** Folders visited since the scan, like the history of a browser tab. */
interface Trail {
  ids: number[];
  at: number;
}
const START: Trail = { ids: [0], at: 0 };

function usePalette(): Palette {
  const [dark, setDark] = useState(() => matchMedia("(prefers-color-scheme: dark)").matches);
  useEffect(() => {
    const query = matchMedia("(prefers-color-scheme: dark)");
    const update = () => setDark(query.matches);
    query.addEventListener("change", update);
    return () => query.removeEventListener("change", update);
  }, []);
  return palettes[dark ? "dark" : "light"];
}

export default function App() {
  const [screen, setScreen] = useState<Screen>({ kind: "opening" });
  const [error, setError] = useState<string | null>(null);
  const palette = usePalette();
  const fail = useCallback((e: unknown) => setError(String(e)), []);

  /** Bumped to make a running scan's late results irrelevant. */
  const run = useRef(0);
  const trail = useRef(START);
  /** Runs one navigation after the other, so quick key presses all count. */
  const queue = useRef(Promise.resolve());

  // Start where the last scan left off.
  useEffect(() => {
    const id = ++run.current;
    const current = () => id === run.current;
    async function restore() {
      const summary = await api.restoreScan();
      const view = summary && (await api.getView(0));
      if (!current()) return;
      setScreen(view ? { kind: "result", summary, restored: true, view, trail: START } : { kind: "volumes" });
    }
    restore().catch((e) => {
      if (!current()) return;
      fail(e);
      setScreen({ kind: "volumes" });
    });
  }, [fail]);

  async function scan(volume: Volume) {
    const id = ++run.current;
    const current = () => id === run.current;
    setError(null);
    setScreen({ kind: "scanning", volume, progress: { files: 0, bytes: 0 } });
    try {
      // The free space may be from long ago.
      const now = (await api.listVolumes()).find((v) => v.mount === volume.mount);
      if (!current()) return;
      const summary = await api.startScan(now ?? volume, (progress) => {
        if (current()) setScreen((s) => (s.kind === "scanning" ? { ...s, progress } : s));
      });
      if (!summary || !current()) return;
      const view = await api.getView(0);
      if (!current()) return;
      trail.current = START;
      setScreen({ kind: "result", summary, restored: false, view, trail: START });
    } catch (e) {
      if (!current()) return;
      fail(e);
      setScreen({ kind: "volumes" });
    }
  }

  // Leaves right away: a worker may stay blocked for a while on a macOS permission prompt.
  function cancel() {
    run.current++;
    setScreen({ kind: "volumes" });
    api.cancelScan().catch(fail);
  }

  const navigate = useCallback(
    (load: (trail: Trail) => Promise<{ view: View; trail: Trail }>) => {
      const id = run.current;
      queue.current = queue.current.then(async () => {
        if (id !== run.current) return;
        try {
          const next = await load(trail.current);
          if (id !== run.current) return;
          trail.current = next.trail;
          setScreen((s) => (s.kind === "result" ? { ...s, ...next } : s));
        } catch (e) {
          if (id === run.current) fail(e);
        }
      });
    },
    [fail],
  );

  const open = useCallback(
    (id: number) =>
      navigate(async ({ ids, at }) => {
        const view = await api.getView(id);
        if (id === ids[at]) return { view, trail: { ids, at } };
        return { view, trail: { ids: [...ids.slice(0, at + 1), id], at: at + 1 } };
      }),
    [navigate],
  );

  /** Goes one step along the trail, dropping folders that were trashed since. */
  const step = useCallback(
    (by: 1 | -1) =>
      navigate(async ({ ids, at }) => {
        const left = [...ids];
        while (left[at + by] !== undefined) {
          const view = await api.getView(left[at + by]).catch(() => null);
          if (view) return { view, trail: { ids: left, at: at + by } };
          left.splice(at + by, 1);
          if (by < 0) at--;
        }
        return { view: await api.getView(left[at]), trail: { ids: left, at } };
      }),
    [navigate],
  );

  return (
    <>
      {error && (
        <div className="error" role="alert">
          {error}
          <button onClick={() => setError(null)}>Dismiss</button>
        </div>
      )}
      {MAC && screen.kind !== "result" && <div className="titlebar" data-tauri-drag-region />}
      {screen.kind === "volumes" && <Volumes onScan={scan} onError={fail} />}
      {screen.kind === "scanning" && <Scanning {...screen} onCancel={cancel} />}
      {screen.kind === "result" && (
        <Result
          {...screen}
          palette={palette}
          onOpen={open}
          onStep={step}
          onError={fail}
          onRescan={() => scan(screen.summary.volume)}
          onDisks={() => {
            run.current++;
            setScreen({ kind: "volumes" });
          }}
        />
      )}
    </>
  );
}

function Volumes({ onScan, onError }: { onScan(v: Volume): void; onError(e: unknown): void }) {
  const [volumes, setVolumes] = useState<Volume[] | null>(null);
  const [fullAccess, setFullAccess] = useState(true);

  // Refresh on focus, to notice plugged-in disks.
  useEffect(() => {
    const load = () => {
      api.listVolumes().then(setVolumes, (e) => {
        setVolumes([]);
        onError(e);
      });
      api.hasFullAccess().then(setFullAccess, onError);
    };
    load();
    window.addEventListener("focus", load);
    return () => window.removeEventListener("focus", load);
  }, [onError]);

  const diskIds = [...new Set(volumes?.map((v) => v.diskId))];
  const disks = diskIds.map((id) => volumes!.filter((v) => v.diskId === id));

  return (
    <main className="volumes">
      <h1>Which disk should Stana look at?</h1>
      {!fullAccess && (
        <div className="notice">
          <p>
            <strong>Some folders are off limits.</strong> Without Full Disk Access, macOS hides folders like Mail and
            asks about others during the scan. Turn it on for Stana, then reopen the app.
          </p>
          <button onClick={() => api.openAccessSettings().catch(onError)}>Open System Settings</button>
        </div>
      )}
      {volumes === null && <p className="muted">Looking for disks…</p>}
      {volumes?.length === 0 && <p className="muted">No disks found.</p>}
      {disks.map((group) => (
        <section key={group[0].diskId}>
          <h2>
            {group[0].diskName}
            <span>
              {group[0].internal ? "Internal" : "External"} · {bytes(group[0].diskSize)}
            </span>
          </h2>
          {group.map((v) => (
            <button key={v.mount} className="volume" onClick={() => onScan(v)}>
              <strong>{v.name}</strong>
              <span className="muted">{v.fileSystem}</span>
              <span className="action">Scan</span>
              <span className="bar">
                <span style={{ width: `${(1 - v.free / v.total) * 100}%` }} />
              </span>
              <span className="muted usage">
                {bytes(v.total - v.free)} used, {bytes(v.free)} free
              </span>
            </button>
          ))}
        </section>
      ))}
    </main>
  );
}

function Scanning({ volume, progress, onCancel }: { volume: Volume; progress: Progress; onCancel(): void }) {
  const share = Math.min(1, progress.bytes / Math.max(1, volume.total - volume.free));
  return (
    <main className="scanning">
      <svg viewBox="0 0 120 120" aria-hidden="true">
        <circle cx="60" cy="60" r="52" />
        <circle cx="60" cy="60" r="52" pathLength="1" strokeDasharray={`${share} 1`} className="value" />
      </svg>
      <h1>Scanning {volume.name}</h1>
      <p className="muted">
        {bytes(progress.bytes)} in {count(progress.files, "file")}
      </p>
      <button onClick={onCancel}>Cancel</button>
    </main>
  );
}

type Mode = "contents" | "largest" | "cleanup";

const TOPICS: Record<Topic, { title: string; note: string }> = {
  projects: {
    title: "Project folders",
    note: "Installed packages and build results. Your project's tools create them again, which can take a while.",
  },
  packages: { title: "Package downloads", note: "Kept by package managers, and downloaded again when needed." },
  xcode: { title: "Xcode", note: "Build results and device files. Xcode creates them again." },
  caches: {
    title: "App caches",
    note: "Apps create them again, and may start slower once. Quit an app before you clear its cache.",
  },
  installers: { title: "Installers", note: "In your Downloads folder. No longer needed once the app is installed." },
};

interface ResultProps {
  summary: Summary;
  /** From an earlier start of the app, so files may have changed since. */
  restored: boolean;
  view: View;
  trail: Trail;
  palette: Palette;
  onOpen(id: number): void;
  onStep(by: 1 | -1): void;
  onError(e: unknown): void;
  onRescan(): void;
  onDisks(): void;
}

function Result(props: ResultProps) {
  const { summary, restored, view, trail, palette, onOpen, onStep, onError, onRescan, onDisks } = props;
  const [hovered, setHovered] = useState<number | null>(null);
  /** The list entry the keyboard acts on. */
  const [selected, setSelected] = useState<number | null>(null);
  const list = useRef<HTMLUListElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const [query, setQuery] = useState("");
  const [mode, setMode] = useState<Mode>("contents");
  const largest = mode === "largest";
  const results = useSearch(view, query.trim(), largest, onError);
  const groups = useCleanup(view, mode === "cleanup", onError);
  const shown = useRef(view);
  const [picks, setPicks] = useState<Pick[]>([]);
  const [reviewing, setReviewing] = useState(false);
  const [trashed, setTrashed] = useState(0);
  const parent = view.path.at(-2)?.id;
  const goUp = useCallback(() => {
    if (parent !== undefined) onOpen(parent);
  }, [parent, onOpen]);

  useEffect(() => setHovered(null), [view]);

  const parents = view.path.map((c) => c.id);
  const contents = () => view.children.map((c) => ({ ...c, parents, location: "" }));
  const items: (Match | Suggestion)[] =
    mode === "cleanup" ? (groups?.flatMap((g) => g.items) ?? []) : (results?.items ?? contents());
  const listKey = mode === "cleanup" ? mode : (results?.key ?? String(view.id));
  /** Entries from anywhere below, instead of the contents of this folder. */
  const scattered = mode === "cleanup" || results !== null;
  const current = items.find((c) => c.id === selected);

  // Select the folder we came out of, or stay on the same entry if it is still listed.
  useLayoutEffect(() => {
    const before = shown.current;
    shown.current = view;
    setSelected((id) => {
      if (id !== null && before.id === view.id) return id;
      const known = [id, ...before.path.map((c) => c.id)];
      return view.children.find((c) => known.includes(c.id))?.id ?? null;
    });
  }, [view]);

  // The selected entry has the real focus, so screen readers follow along.
  useEffect(() => {
    if (selected === null) return;
    const entry = list.current!.querySelector<HTMLElement>(`[data-id="${selected}"]`);
    if (!entry) return;
    entry.focus();
    if (MAC) api.quickLook("update", selected).catch(onError);
  }, [selected, listKey, onError]);

  // The preview must not outlive the scan it belongs to.
  useEffect(() => {
    if (MAC) return () => void api.quickLook("close").catch(onError);
  }, [onError]);

  /** Why a child cannot be picked, if so. */
  function blocked(child: Match) {
    if (child.protected) return "Protected, because the system, your account or an app needs it";
    const covering = picks.find((p) => child.parents.includes(p.id));
    return covering && `Already included with ${covering.name}`;
  }

  function endSearch() {
    setQuery("");
    setMode("contents");
  }

  /** Files of the listed folder are where they are; everything else can be gone to. */
  const leadsAway = (child: Match) => child.isDir || scattered || child.parents.at(-1) !== view.id;

  function openMenu(child: Match) {
    showMenu(child, isPicked(child), Boolean(blocked(child)), {
      open: leadsAway(child) ? () => openItem(child) : undefined,
      preview: () => api.quickLook("toggle", child.id).catch(onError),
      reveal: () => api.reveal(child.id).catch(onError),
      copyPath: () => api.copyPath(child.id).catch(onError),
      pick: () => setPicks((picks) => toggle(picks, toPick(child, child.parents))),
    }).catch(onError);
  }

  /** Opens a folder, or the folder around a file that was found. */
  function openItem(child: Match) {
    if (!leadsAway(child)) return;
    endSearch();
    setSelected(child.id);
    onOpen(child.isDir ? child.id : child.parents.at(-1)!);
  }

  /** Steps out of the preview, the search and the folder, in that order. */
  async function leave() {
    if (MAC && (await api.quickLook("close"))) return;
    if (query || mode !== "contents") endSearch();
    else goUp();
  }

  const isPicked = (child: Match) => picks.some((p) => p.id === child.id);
  const allPicked = (group: Match[]) => group.every((c) => isPicked(c) || blocked(c));

  function pickAll(group: Match[]) {
    const change = allPicked(group) ? group.filter(isPicked) : group.filter((c) => !isPicked(c) && !blocked(c));
    setPicks(change.reduce((all, c) => toggle(all, toPick(c, c.parents)), picks));
  }

  /** The slice of an entry, or of the closest folder around it that has one. */
  function slice(child: Match) {
    const drawn = new Set(view.arcs.map((a) => a.id));
    return [...child.parents, child.id].reverse().find((id) => drawn.has(id)) ?? null;
  }

  function showCleanup() {
    setQuery("");
    setMode("cleanup");
  }

  /** Returns false to leave the key press to the browser. */
  function press(command: Command, e: KeyboardEvent): boolean {
    // The search field needs most keys for itself.
    if (e.target === field.current) {
      if (command === "open") command = "next";
      if (!["next", "leave", "rescan", "find", "largest"].includes(command)) return false;
    }
    // Enter and Space press a button that has the focus.
    const button = document.activeElement?.closest("button");
    if ((e.key === "Enter" || e.key === " ") && button && !button.matches(".entry")) return false;
    const once = ["largest", "rescan", "open", "preview", "pick"].includes(command);
    return (once && e.repeat) || perform(command);
  }

  /** Returns false if there is nothing to act on. */
  function perform(command: Command): boolean {
    const index = items.findIndex((c) => c.id === selected);
    const child = items[index];
    const last = items.length - 1;
    const select = (i: number) => {
      setHovered(null);
      if (last >= 0) setSelected(items[Math.min(last, Math.max(0, i))].id);
    };
    switch (command) {
      case "up":
        goUp();
        return true;
      case "leave":
        leave().catch(onError);
        return true;
      case "find":
        field.current!.focus();
        field.current!.select();
        return true;
      case "largest":
        setMode(largest ? "contents" : "largest");
        return true;
      case "contents":
        endSearch();
        return true;
      case "cleanup":
        showCleanup();
        return true;
      case "disks":
        onDisks();
        return true;
      case "back":
        onStep(-1);
        return true;
      case "forward":
        onStep(1);
        return true;
      case "rescan":
        onRescan();
        return true;
      case "next":
        select(index + 1);
        return true;
      case "previous":
        select(index < 0 ? last : index - 1);
        return true;
      case "first":
        select(0);
        return true;
      case "last":
        select(last);
        return true;
    }
    // The rest acts on the selected entry.
    if (!child) return false;
    if (command === "open") openItem(child);
    if (command === "preview") api.quickLook("toggle", child.id).catch(onError);
    if (command === "reveal") api.reveal(child.id).catch(onError);
    if (command === "pick" && !blocked(child)) setPicks(toggle(picks, toPick(child, child.parents)));
    return true;
  }

  // Always the latest, so the listeners below need not be replaced on every change.
  const onCommand = useRef(press);
  useLayoutEffect(() => {
    onCommand.current = press;
  });

  const entry = current !== undefined;
  useMenuBar(
    reviewing
      ? {}
      : {
          back: trail.at > 0,
          forward: trail.at < trail.ids.length - 1,
          up: parent !== undefined,
          open: entry && leadsAway(current),
          preview: entry,
          reveal: entry,
          pick: entry && !blocked(current),
          rescan: true,
          find: true,
          contents: true,
          largest: true,
          cleanup: true,
          disks: true,
        },
    perform,
  );

  useEffect(() => {
    if (reviewing) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.isComposing) return;
      const command = commandFor(e);
      if (command && onCommand.current(command, e)) e.preventDefault();
    };
    // The side buttons of a mouse.
    const onMouse = (e: MouseEvent) => {
      if (e.button !== 3 && e.button !== 4) return;
      e.preventDefault();
      onStep(e.button === 3 ? -1 : 1);
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("mouseup", onMouse);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("mouseup", onMouse);
    };
  }, [onStep, reviewing]);

  function unpick(pick: Pick) {
    const rest = picks.filter((p) => p.id !== pick.id);
    setPicks(rest);
    if (rest.length === 0) setReviewing(false);
  }

  async function trash() {
    try {
      const { trashed: gone, failed } = await api.moveToTrash(picks);
      setTrashed((size) => size + total(picks.filter((p) => gone.includes(p.id))));
      setPicks(picks.filter((p) => !gone.includes(p.id)));
      if (failed.length > 0) onError(failed.map((f) => `${f.path}: ${f.reason}`).join("\n"));
      // Stay here, or go up to the closest folder that still exists.
      const lost = view.path.findIndex((c) => gone.includes(c.id));
      onOpen(lost > 0 ? view.path[lost - 1].id : view.id);
    } catch (e) {
      onError(e);
    }
    setReviewing(false);
  }

  const { volume } = summary;
  const missing = volume.isSystem ? volume.total - volume.free - summary.size : 0;

  const row = (c: Match | Suggestion) => (
    <li
      key={c.id}
      className={c.id === selected ? "selected" : !scattered && c.id === hovered ? "hovered" : undefined}
      onMouseEnter={() => setHovered(slice(c))}
      onMouseLeave={() => setHovered(null)}
      onContextMenu={() => {
        setSelected(c.id);
        openMenu(c);
      }}
    >
      <button
        className={scattered ? "entry found" : "entry"}
        data-id={c.id}
        aria-current={c.id === selected || undefined}
        onClick={() => (c.isDir ? openItem(c) : setSelected(c.id))}
        onDoubleClick={() => !c.isDir && openItem(c)}
      >
        <span className="swatch" style={{ background: palette.fill(c.branch, 0).base }} />
        <span className="name" title={scattered ? c.path : c.name}>
          {c.name}
          {c.isDir && <span className="muted"> ›</span>}
          {c.location && <span className="muted location">{shortPath(c.location, SEPARATOR)}</span>}
          {"lastUsed" in c && c.lastUsed !== null && (
            <span className="muted location">Changed {ago(c.lastUsed)}</span>
          )}
        </span>
        {!scattered && <span className="muted share">{percent(view.size ? c.size / view.size : 0)}</span>}
        <span className="size">{bytes(c.size)}</span>
      </button>
      <button
        className="reveal"
        title={`Show in ${FILE_MANAGER}`}
        aria-label={`Show ${c.name} in ${FILE_MANAGER}`}
        onClick={() => api.reveal(c.id).catch(onError)}
      >
        <svg viewBox="0 0 16 16" aria-hidden="true">
          <path d="M6 3H3v10h10v-3M9 3h4v4M13 3 7.5 8.5" />
        </svg>
      </button>
      <PickButton
        child={c}
        picked={isPicked(c)}
        blocked={blocked(c)}
        onToggle={() => setPicks(toggle(picks, toPick(c, c.parents)))}
      />
    </li>
  );

  return (
    <main className="result">
      <Toolbar
        path={view.path}
        canGoBack={trail.at > 0}
        canGoForward={trail.at < trail.ids.length - 1}
        onBack={() => onStep(-1)}
        onForward={() => onStep(1)}
        onOpen={onOpen}
        onRescan={onRescan}
        onDisks={onDisks}
      />
      <Sunburst
        view={view}
        palette={palette}
        hovered={hovered ?? (current ? slice(current) : null)}
        onHover={setHovered}
        onOpen={onOpen}
        onUp={goUp}
        onMenu={(id) => api.getItem(id).then(openMenu, onError)}
      />
      <aside>
        <h2>
          {mode === "cleanup" ? "Suggestions for this scan" : view.path.at(-1)!.name}
          <span>
            {mode === "cleanup"
              ? groups && bytes(groups.reduce((sum, g) => sum + g.size, 0))
              : `${bytes(view.size)}, ${count(view.files, "file")}`}
          </span>
        </h2>
        <div className="search">
          <input
            ref={field}
            type="search"
            value={query}
            placeholder={`Search in ${view.path.at(-1)!.name}`}
            title={`Search by name (${KEYS.find})`}
            aria-label="Search by name"
            autoComplete="off"
            autoCorrect="off"
            autoCapitalize="off"
            spellCheck={false}
            onChange={(e) => {
              setQuery(e.target.value);
              // Suggestions are not searched, so typing leaves them.
              if (mode === "cleanup") setMode("contents");
            }}
            onFocus={() => setSelected(null)}
          />
          <div className="modes" role="group" aria-label="What to list">
            <button aria-pressed={mode === "contents"} onClick={() => setMode("contents")}>
              Contents
            </button>
            <button
              aria-pressed={largest}
              title={`Largest files in here, at any depth (${KEYS.largest})`}
              onClick={() => setMode("largest")}
            >
              Largest files
            </button>
            <button
              aria-pressed={mode === "cleanup"}
              title="Spots in the whole scan that are safe to clear"
              onClick={showCleanup}
            >
              Clean up
            </button>
          </div>
        </div>
        {mode === "cleanup" && (!groups || groups.length === 0) && (
          <p className="muted">{groups ? "Nothing worth clearing was found." : "Looking for suggestions…"}</p>
        )}
        {results?.total === 0 && (
          <p className="muted">
            {results.query ? `No ${largest ? "file" : "name"} in here matches “${results.query}”.` : "No files in here."}
          </p>
        )}
        {!scattered && view.children.length === 0 && view.unlistedCount === 0 && <p className="muted">Nothing readable in here.</p>}
        <ul key={listKey} ref={list}>
          {mode === "cleanup"
            ? groups?.map((g) => (
                <Fragment key={g.topic}>
                  <li className="group">
                    <div>
                      <strong>{TOPICS[g.topic].title}</strong>
                      <span className="size">{bytes(g.size)}</span>
                    </div>
                    <p className="muted">{TOPICS[g.topic].note}</p>
                    <button onClick={() => pickAll(g.items)}>{allPicked(g.items) ? "Unpick all" : "Pick all"}</button>
                  </li>
                  {g.items.map(row)}
                  {g.total > g.items.length && (
                    <li className="unlisted muted">And {count(g.total - g.items.length, "smaller one")}</li>
                  )}
                </Fragment>
              ))
            : items.map(row)}
          {results && results.total > items.length && (
            <li className="unlisted muted">And {count(results.total - items.length, "smaller one")}</li>
          )}
          {!scattered && view.unlistedCount > 0 && (
            <li className="unlisted muted">
              {view.children.length > 0 && "And "}
              {view.unlistedSize > 0
                ? `${count(view.unlistedCount, "smaller item")}, ${bytes(view.unlistedSize)}`
                : `${count(view.unlistedCount, "item")} taking up no space`}
            </li>
          )}
        </ul>
        {picks.length > 0 && (
          <div className="tray">
            <span>
              {count(picks.length, "item")} picked, {bytes(total(picks))}
            </span>
            <button onClick={() => setPicks([])}>Clear</button>
            <button className="primary" onClick={() => setReviewing(true)}>
              Review
            </button>
          </div>
        )}
        {trashed > 0 && (
          <div className="tray">
            <span>
              {bytes(trashed)} moved to the {TRASH}. Empty it to free the space.
            </span>
            <button onClick={() => api.openTrash().catch(onError)}>Open {TRASH}</button>
          </div>
        )}
        {(restored || summary.unreadable > 0 || missing > 1e9) && (
          <footer className="muted">
            {restored && (
              <p>
                Scanned {dateTime(summary.scannedAt)}. Files may have changed since.{" "}
                <button onClick={onRescan}>Scan again</button>
              </p>
            )}
            {summary.unreadable > 0 && <p>{count(summary.unreadable, "folder")} could not be read.</p>}
            {missing > 1e9 && (
              <p>
                {bytes(missing)} in use on this disk was not found in files. That can be protected folders or snapshots.
              </p>
            )}
          </footer>
        )}
      </aside>
      {reviewing && (
        <Review picks={picks} onRemove={unpick} onConfirm={trash} onClose={() => setReviewing(false)} />
      )}
    </main>
  );
}

interface PickButtonProps {
  child: Child;
  picked: boolean;
  blocked: string | undefined;
  onToggle(): void;
}

function PickButton({ child, picked, blocked, onToggle }: PickButtonProps) {
  return (
    <button
      className="pick"
      aria-pressed={picked}
      disabled={Boolean(blocked)}
      title={blocked || `${picked ? "Don't remove" : "Pick for removal"} (${KEYS.pick})`}
      aria-label={`Pick ${child.name} for removal`}
      onClick={onToggle}
    >
      <svg viewBox="0 0 16 16" aria-hidden="true">
        {picked ? (
          <path d="m3.5 8.5 3 3 6-7" />
        ) : child.protected ? (
          <path d="M4 7.5h8v5.5H4zM5.5 7.5V5a2.5 2.5 0 0 1 5 0v2.5" />
        ) : (
          <path d="M3 4.5h10M6 4.5V3h4v1.5M4.5 4.5 5 13h6l.5-8.5" />
        )}
      </svg>
    </button>
  );
}

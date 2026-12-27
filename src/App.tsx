import { useCallback, useEffect, useRef, useState } from "react";
import * as api from "./api";
import type { Progress, Summary, View, Volume } from "./api";
import { bytes, count, percent } from "./format";
import { palettes, type Palette } from "./palette";
import Sunburst from "./Sunburst";

type Screen =
  | { kind: "volumes" }
  | { kind: "scanning"; volume: Volume; progress: Progress }
  | { kind: "result"; volume: Volume; summary: Summary; view: View };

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
  const [screen, setScreen] = useState<Screen>({ kind: "volumes" });
  const [error, setError] = useState<string | null>(null);
  const palette = usePalette();
  const fail = useCallback((e: unknown) => setError(String(e)), []);

  /** Bumped to make a running scan's late results irrelevant. */
  const run = useRef(0);

  async function scan(volume: Volume) {
    const id = ++run.current;
    const current = () => id === run.current;
    setError(null);
    setScreen({ kind: "scanning", volume, progress: { files: 0, bytes: 0 } });
    try {
      const summary = await api.startScan(volume, (progress) => {
        if (current()) setScreen((s) => (s.kind === "scanning" ? { ...s, progress } : s));
      });
      if (!summary || !current()) return;
      const view = await api.getView(0);
      if (current()) setScreen({ kind: "result", volume, summary, view });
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

  const open = useCallback(
    async (id: number) => {
      try {
        const view = await api.getView(id);
        setScreen((s) => (s.kind === "result" ? { ...s, view } : s));
      } catch (e) {
        fail(e);
      }
    },
    [fail],
  );

  return (
    <>
      {error && (
        <div className="error" role="alert">
          {error}
          <button onClick={() => setError(null)}>Dismiss</button>
        </div>
      )}
      {screen.kind === "volumes" && <Volumes onScan={scan} onError={fail} />}
      {screen.kind === "scanning" && <Scanning {...screen} onCancel={cancel} />}
      {screen.kind === "result" && (
        <Result
          {...screen}
          palette={palette}
          onOpen={open}
          onError={fail}
          onRescan={() => scan(screen.volume)}
          onDisks={() => setScreen({ kind: "volumes" })}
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

interface ResultProps {
  volume: Volume;
  summary: Summary;
  view: View;
  palette: Palette;
  onOpen(id: number): void;
  onError(e: unknown): void;
  onRescan(): void;
  onDisks(): void;
}

function Result({ volume, summary, view, palette, onOpen, onError, onRescan, onDisks }: ResultProps) {
  const [hovered, setHovered] = useState<number | null>(null);
  const parent = view.path.at(-2)?.id;
  const goUp = useCallback(() => {
    if (parent !== undefined) onOpen(parent);
  }, [parent, onOpen]);

  useEffect(() => setHovered(null), [view]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" || e.key === "Backspace") goUp();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [goUp]);

  const missing = volume.isSystem ? volume.total - volume.free - summary.size : 0;

  return (
    <main className="result">
      <header>
        <nav aria-label="Folder path">
          {view.path.map((c, i) => (
            <button key={c.id} onClick={() => onOpen(c.id)} disabled={i === view.path.length - 1}>
              {c.name}
            </button>
          ))}
        </nav>
        <button onClick={onRescan}>Scan again</button>
        <button onClick={onDisks}>All disks</button>
      </header>
      <Sunburst view={view} palette={palette} hovered={hovered} onHover={setHovered} onOpen={onOpen} onUp={goUp} />
      <aside>
        <h2>
          {view.path.at(-1)!.name}
          <span>
            {bytes(view.size)}, {count(view.files, "file")}
          </span>
        </h2>
        {view.children.length === 0 && <p className="muted">Nothing readable in here.</p>}
        <ul key={view.id}>
          {view.children.map((c) => (
            <li
              key={c.id}
              className={c.id === hovered ? "hovered" : undefined}
              onMouseEnter={() => setHovered(c.id)}
              onMouseLeave={() => setHovered(null)}
            >
              <button className="entry" disabled={!c.isDir} onClick={() => onOpen(c.id)}>
                <span className="swatch" style={{ background: palette.fill(c.branch, 0).base }} />
                <span className="name" title={c.name}>
                  {c.name}
                  {c.isDir && <span className="muted"> ›</span>}
                </span>
                <span className="muted share">{percent(view.size ? c.size / view.size : 0)}</span>
                <span className="size">{bytes(c.size)}</span>
              </button>
              <button
                className="reveal"
                title="Show in Finder"
                aria-label={`Show ${c.name} in Finder`}
                onClick={() => api.reveal(c.id).catch(onError)}
              >
                <svg viewBox="0 0 16 16" aria-hidden="true">
                  <path d="M6 3H3v10h10v-3M9 3h4v4M13 3 7.5 8.5" />
                </svg>
              </button>
            </li>
          ))}
        </ul>
        {view.unlistedCount > 0 && (
          <p className="muted">
            And {count(view.unlistedCount, "smaller item")}, {bytes(view.unlistedSize)}
          </p>
        )}
        {(summary.unreadable > 0 || missing > 1e9) && (
          <footer className="muted">
            {summary.unreadable > 0 && <p>{count(summary.unreadable, "folder")} could not be read.</p>}
            {missing > 1e9 && (
              <p>
                {bytes(missing)} in use on this disk was not found in files. That can be protected folders or snapshots.
              </p>
            )}
          </footer>
        )}
      </aside>
    </main>
  );
}

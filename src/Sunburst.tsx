import { useEffect, useRef, useState } from "react";
import type { Arc, View } from "./api";
import { bytes, percent } from "./format";
import type { Palette } from "./palette";

const RINGS = 6;
const TAU = Math.PI * 2;
const ZOOM_MS = 420;
/** Radii as shares of the outer radius: center, then each ring, thinning outward. */
const EDGES = [0.27, 0.43, 0.57, 0.695, 0.81, 0.91, 1];
const CENTER = EDGES[0];

/** Maps the current view's coordinates onto the screen while zooming. */
interface Transform {
  offset: number;
  scale: number;
  depth: number;
}
const REST: Transform = { offset: 0, scale: 1, depth: 0 };

interface Props {
  view: View;
  palette: Palette;
  hovered: number | null;
  onHover(id: number | null): void;
  onOpen(id: number): void;
  onUp(): void;
  onMenu(id: number): void;
}

/** Where the zoom into `next` starts, so the clicked arc grows into the full circle. */
function zoomFrom(previous: View, next: View): Transform {
  const opened = previous.arcs.find((a) => a.id === next.id);
  if (opened) {
    return { offset: opened.start, scale: opened.end - opened.start, depth: opened.depth + 1 };
  }
  const left = next.arcs.find((a) => a.id === previous.id);
  if (left) {
    const share = left.end - left.start;
    return { offset: -left.start / share, scale: 1 / share, depth: -(left.depth + 1) };
  }
  return REST;
}

/** Radius share for a possibly fractional ring edge. */
function edge(i: number): number {
  if (i <= 0) return i <= -1 ? 0 : CENTER * (1 + i);
  if (i >= RINGS) return 1;
  const low = Math.floor(i);
  return EDGES[low] + (EDGES[low + 1] - EDGES[low]) * (i - low);
}

const clamp = (v: number) => Math.min(1, Math.max(0, v));

function draw(
  canvas: HTMLCanvasElement,
  size: number,
  view: View,
  palette: Palette,
  hovered: Arc | null,
  t: Transform,
  labels: boolean,
) {
  const dpr = window.devicePixelRatio || 1;
  const pixels = Math.round(size * dpr);
  if (canvas.width !== pixels) canvas.width = canvas.height = pixels;
  const ctx = canvas.getContext("2d")!;
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, size, size);
  ctx.translate(size / 2, size / 2);
  const radius = size / 2 - 2;

  for (const arc of view.arcs) {
    const start = clamp(t.offset + arc.start * t.scale);
    const end = clamp(t.offset + arc.end * t.scale);
    const inner = edge(arc.depth + t.depth) * radius;
    const outer = edge(arc.depth + 1 + t.depth) * radius;
    if (end <= start || outer - inner < 0.5) continue;
    const from = start * TAU - Math.PI / 2;
    const to = end * TAU - Math.PI / 2;
    const fill = palette.fill(arc.branch, arc.depth);
    ctx.beginPath();
    ctx.arc(0, 0, outer, from, to);
    ctx.arc(0, 0, inner, to, from, true);
    ctx.closePath();
    ctx.fillStyle = arc === hovered ? fill.hover : fill.base;
    ctx.globalAlpha = arc.id === null ? 0.45 : 1;
    ctx.fill();
    ctx.globalAlpha = 1;
    // Gap between neighbours, thinner for slivers so they stay visible.
    ctx.strokeStyle = palette.surface;
    ctx.lineWidth = Math.min(1.5, (to - from) * outer * 0.25);
    ctx.stroke();
  }

  if (!labels) return;
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  for (const arc of view.arcs) {
    if (arc.depth > 2 || arc.id === null) continue;
    const inner = EDGES[arc.depth] * radius;
    const outer = EDGES[arc.depth + 1] * radius;
    const middle = (inner + outer) / 2;
    const angle = ((arc.start + arc.end) / 2) * TAU;
    ctx.font = `${arc.depth === 0 ? 600 : 500} ${arc.depth === 0 ? 12 : 11}px system-ui, sans-serif`;
    const width = ctx.measureText(arc.name).width;
    // Straight text must fit between the arc's ends and inside its curved band.
    const spread = Math.min(((arc.end - arc.start) * TAU) / 2, Math.PI / 2);
    const chord = 2 * (middle - 6) * Math.sin(spread) - 12;
    const corner = Math.hypot(width / 2, middle + 7);
    if (width > chord || corner > outer - 1 || middle - 7 < inner + 1) continue;
    ctx.save();
    ctx.rotate(angle);
    ctx.translate(0, -middle);
    // Keep the lower half upright.
    if (angle > Math.PI / 2 && angle < Math.PI * 1.5) ctx.rotate(Math.PI);
    ctx.fillStyle = palette.fill(arc.branch, arc.depth).text;
    ctx.fillText(arc.name, 0, 0);
    ctx.restore();
  }
}

export default function Sunburst({ view, palette, hovered, onHover, onOpen, onUp, onMenu }: Props) {
  const box = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const [size, setSize] = useState(0);
  const [pointer, setPointer] = useState<{ x: number; y: number; arc: Arc } | null>(null);
  const shown = useRef(view);
  const zoom = useRef<{ from: Transform; startedAt: number } | null>(null);

  useEffect(() => {
    const observer = new ResizeObserver(([entry]) => {
      const { width, height } = entry.contentRect;
      setSize(Math.floor(Math.min(width, height)));
    });
    observer.observe(box.current!);
    return () => observer.disconnect();
  }, []);

  useEffect(() => setPointer(null), [view]);

  const highlighted = pointer?.arc ?? view.arcs.find((a) => a.id !== null && a.id === hovered) ?? null;

  useEffect(() => {
    if (size === 0) return;
    if (shown.current !== view) {
      const from = zoomFrom(shown.current, view);
      shown.current = view;
      const still = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
      zoom.current = from === REST || still ? null : { from, startedAt: performance.now() };
    }
    let frame = 0;
    const render = (now: number) => {
      let t = REST;
      if (zoom.current) {
        const { from, startedAt } = zoom.current;
        const progress = clamp((now - startedAt) / ZOOM_MS);
        if (progress < 1) {
          const left = (1 - progress) ** 3;
          t = {
            offset: from.offset * left,
            scale: 1 + (from.scale - 1) * left,
            depth: from.depth * left,
          };
          frame = requestAnimationFrame(render);
        } else {
          zoom.current = null;
        }
      }
      draw(canvas.current!, size, view, palette, highlighted, t, t === REST);
    };
    render(performance.now());
    return () => cancelAnimationFrame(frame);
  }, [view, palette, size, highlighted]);

  /** The arc under the pointer, "center", or null. */
  function hit(event: React.MouseEvent): Arc | "center" | null {
    if (zoom.current) return null;
    const rect = canvas.current!.getBoundingClientRect();
    const x = event.clientX - rect.left - size / 2;
    const y = event.clientY - rect.top - size / 2;
    const distance = Math.hypot(x, y) / (size / 2 - 2);
    if (distance < CENTER) return "center";
    const depth = EDGES.findIndex((e) => distance < e) - 1;
    if (depth < 0) return null;
    const turn = ((Math.atan2(y, x) + Math.PI / 2 + TAU) % TAU) / TAU;
    return view.arcs.find((a) => a.depth === depth && turn >= a.start && turn < a.end) ?? null;
  }

  function move(event: React.MouseEvent) {
    const target = hit(event);
    const arc = target === "center" ? null : target;
    const rect = box.current!.getBoundingClientRect();
    setPointer(arc && { x: event.clientX - rect.left, y: event.clientY - rect.top, arc });
    onHover(arc?.id ?? null);
  }

  function click(event: React.MouseEvent) {
    const target = hit(event);
    if (target === "center") onUp();
    else if (target?.isDir && target.id !== null) onOpen(target.id);
  }

  const canGoUp = view.path.length > 1;
  const width = box.current?.clientWidth ?? 0;

  return (
    <div className="sunburst" ref={box}>
      <canvas
        ref={canvas}
        role="img"
        aria-label={`Storage chart of ${view.path.at(-1)!.name}. The list beside it has the same contents.`}
        style={{ width: size, height: size, cursor: pointer?.arc.isDir ? "pointer" : "default" }}
        onMouseMove={move}
        onMouseLeave={() => {
          setPointer(null);
          onHover(null);
        }}
        onClick={click}
        onContextMenu={(e) => {
          const target = hit(e);
          if (target !== "center" && target && target.id !== null) onMenu(target.id);
        }}
      />
      <button
        className="center"
        style={{ width: size * CENTER * 0.94, height: size * CENTER * 0.94 }}
        onClick={onUp}
        disabled={!canGoUp}
        aria-label={canGoUp ? `Up to ${view.path.at(-2)!.name}` : undefined}
      >
        <strong>{bytes(view.size)}</strong>
        <span className="name">{view.path.at(-1)!.name}</span>
        {canGoUp && <span className="hint">Click to go up</span>}
      </button>
      {pointer && (
        <div
          className="tooltip"
          style={{
            top: pointer.y + 16,
            ...(pointer.x > width / 2 ? { right: width - pointer.x + 12 } : { left: pointer.x + 12 }),
          }}
        >
          <strong>{pointer.arc.name}</strong>
          <span>
            {bytes(pointer.arc.size)} · {percent(pointer.arc.size / view.size)}
          </span>
        </div>
      )}
    </div>
  );
}

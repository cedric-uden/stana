import { useEffect, useRef, useState } from "react";
import type { Child, View } from "./api";
import { bytes, count } from "./format";
import { TRASH } from "./system";

/** An item picked for the trash. */
export interface Pick {
  id: number;
  name: string;
  path: string;
  size: number;
  /** Ids of all folders above it. */
  parents: number[];
}

export const toPick = (child: Child, view: View): Pick => ({
  id: child.id,
  name: child.name,
  path: child.path,
  size: child.size,
  parents: view.path.map((c) => c.id),
});

/** Adds or removes `pick`. A folder replaces anything already picked inside it. */
export function toggle(picks: Pick[], pick: Pick): Pick[] {
  if (picks.some((p) => p.id === pick.id)) return picks.filter((p) => p.id !== pick.id);
  return [...picks.filter((p) => !p.parents.includes(pick.id)), pick];
}

export const total = (picks: Pick[]) => picks.reduce((sum, p) => sum + p.size, 0);

interface Props {
  picks: Pick[];
  onRemove(pick: Pick): void;
  onConfirm(): Promise<void>;
  onClose(): void;
}

export default function Review({ picks, onRemove, onConfirm, onClose }: Props) {
  const dialog = useRef<HTMLDialogElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    dialog.current!.showModal();
    // Start on the harmless choice.
    cancel.current!.focus();
  }, []);

  async function confirm() {
    setBusy(true);
    await onConfirm();
  }

  return (
    <dialog
      ref={dialog}
      aria-labelledby="review-title"
      onCancel={(e) => busy && e.preventDefault()}
      onClose={onClose}
    >
      <h1 id="review-title">
        Move {count(picks.length, "item")} to the {TRASH}?
      </h1>
      <p className="muted">
        You can still get them back from there. Items in synced folders, such as iCloud Drive or OneDrive, also
        disappear from your other devices.
      </p>
      <ul>
        {picks.map((p) => (
          <li key={p.id}>
            <span className="picked">
              <strong>{p.name}</strong>
              <span className="muted">{p.path}</span>
            </span>
            <span className="size">{bytes(p.size)}</span>
            <button onClick={() => onRemove(p)} disabled={busy} aria-label={`Keep ${p.name}`}>
              Keep
            </button>
          </li>
        ))}
      </ul>
      <footer>
        <span className="muted">Up to {bytes(total(picks))} once the {TRASH} is emptied</span>
        <button ref={cancel} onClick={() => dialog.current!.close()} disabled={busy}>
          Cancel
        </button>
        <button className="danger" onClick={confirm} disabled={busy}>
          {busy ? "Moving…" : `Move to ${TRASH}`}
        </button>
      </footer>
    </dialog>
  );
}

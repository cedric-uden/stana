import { useLayoutEffect, useRef } from "react";
import type { View } from "./api";
import { KEYS } from "./system";

interface Props {
  path: View["path"];
  canGoBack: boolean;
  canGoForward: boolean;
  onBack(): void;
  onForward(): void;
  onOpen(id: number): void;
  onRescan(): void;
  onDisks(): void;
}

/** On macOS this row is also the title bar, so its empty parts drag the window. */
export default function Toolbar(props: Props) {
  const { path, canGoBack, canGoForward, onBack, onForward, onOpen, onRescan, onDisks } = props;
  const nav = useRef<HTMLElement>(null);

  // Keep the current folder in sight when the path is too long.
  useLayoutEffect(() => {
    nav.current!.scrollLeft = nav.current!.scrollWidth;
  }, [path]);

  return (
    <header className="toolbar" data-tauri-drag-region>
      <IconButton label="Back" keys={KEYS.back} icon="M10 3 5 8l5 5" disabled={!canGoBack} onClick={onBack} />
      <IconButton label="Forward" keys={KEYS.forward} icon="m6 3 5 5-5 5" disabled={!canGoForward} onClick={onForward} />
      <nav ref={nav} aria-label="Folder path" data-tauri-drag-region>
        <button onClick={onDisks}>Disks</button>
        {path.map((c, i) =>
          i === path.length - 1 ? (
            <span key={c.id} aria-current="page" data-tauri-drag-region>
              {c.name}
            </span>
          ) : (
            <button key={c.id} onClick={() => onOpen(c.id)} title={i === path.length - 2 ? `Up (${KEYS.up})` : undefined}>
              {c.name}
            </button>
          ),
        )}
      </nav>
      <IconButton
        label="Scan again"
        keys={KEYS.rescan}
        icon="M13 8a5 5 0 1 1-1.6-3.7M13 2.2v2.6h-2.6"
        onClick={onRescan}
      />
    </header>
  );
}

interface IconButtonProps {
  label: string;
  keys: string;
  icon: string;
  disabled?: boolean;
  onClick(): void;
}

function IconButton({ label, keys, icon, disabled, onClick }: IconButtonProps) {
  return (
    <button className="icon" title={`${label} (${keys})`} aria-label={label} disabled={disabled} onClick={onClick}>
      <svg viewBox="0 0 16 16" aria-hidden="true">
        <path d={icon} />
      </svg>
    </button>
  );
}

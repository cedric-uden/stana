import { getCurrentWebview } from "@tauri-apps/api/webview";
import { getCurrentWindow } from "@tauri-apps/api/window";

/** What this operating system calls things. */
const windows = navigator.userAgent.includes("Windows");
export const MAC = navigator.userAgent.includes("Mac");

export const FILE_MANAGER = windows ? "Explorer" : "Finder";
export const TRASH = windows ? "Recycle Bin" : "Trash";

export const KEYS = MAC
  ? { back: "⌘←", forward: "⌘→", up: "⌘↑", rescan: "⌘R" }
  : { back: "Alt+←", forward: "Alt+→", up: "Alt+↑", rescan: "Ctrl+R" };

export type Command = "back" | "forward" | "up" | "rescan";

const ARROWS: Record<string, Command> = { ArrowLeft: "back", ArrowRight: "forward", ArrowUp: "up" };

/** The command a key press stands for on this system, if any. */
export function commandFor(e: KeyboardEvent): Command | undefined {
  if (e.shiftKey) return;
  const plain = !e.metaKey && !e.ctrlKey && !e.altKey;
  if (plain) return e.key === "Escape" || e.key === "Backspace" ? "up" : undefined;
  const main = MAC ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.altKey;
  if (main && !e.altKey && e.key.toLowerCase() === "r") return "rescan";
  // Finder's own keys. The bracket needs Option on some keyboard layouts.
  if (MAC && main && e.key === "[") return "back";
  if (MAC && main && e.key === "]") return "forward";
  const go = MAC ? main && !e.altKey : e.altKey && !e.ctrlKey && !e.metaKey;
  return go ? ARROWS[e.key] : undefined;
}

/** Lets the styles make room for the window buttons, which macOS hides in full screen. */
export function markWindow() {
  if (!MAC) return;
  const root = document.documentElement;
  const appWindow = getCurrentWindow();
  const update = async () => root.classList.toggle("window-buttons", !(await appWindow.isFullscreen()));
  root.classList.add("window-buttons");
  update().catch(console.error);
  let settled: number | undefined;
  appWindow
    .onResized(() => {
      update().catch(console.error);
      // Leaving full screen takes the keyboard away from the page, so ask for it back.
      clearTimeout(settled);
      settled = window.setTimeout(() => getCurrentWebview().setFocus().catch(console.error), 100);
    })
    .catch(console.error);
}

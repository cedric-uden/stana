import { getCurrentWebview } from "@tauri-apps/api/webview";
import { getCurrentWindow } from "@tauri-apps/api/window";

/** What this operating system calls things. */
const windows = navigator.userAgent.includes("Windows");
export const MAC = navigator.userAgent.includes("Mac");

export const FILE_MANAGER = windows ? "Explorer" : "Finder";
export const TRASH = windows ? "Recycle Bin" : "Trash";

export const KEYS = MAC
  ? { back: "⌘←", forward: "⌘→", up: "⌘↑", rescan: "⌘R", pick: "⌘⌫" }
  : { back: "Alt+←", forward: "Alt+→", up: "Alt+↑", rescan: "Ctrl+R", pick: "Delete" };

export type Command =
  | "back"
  | "forward"
  | "up"
  | "leave"
  | "rescan"
  | "next"
  | "previous"
  | "first"
  | "last"
  | "open"
  | "preview"
  | "pick";

const PLAIN: Record<string, Command> = {
  Escape: "leave",
  Backspace: "up",
  ArrowDown: "next",
  ArrowUp: "previous",
  Home: "first",
  End: "last",
  Enter: "open",
  ...(MAC ? { " ": "preview" } : { Delete: "pick" }),
};

/** With the key that navigates: Command on macOS, Alt on Windows. */
const GO: Record<string, Command> = {
  ArrowLeft: "back",
  ArrowRight: "forward",
  ArrowUp: "up",
  ArrowDown: "open",
  // Finder's own keys. The brackets need Option on some keyboard layouts.
  ...(MAC && { "[": "back", "]": "forward", Backspace: "pick" }),
};

/** The command a key press stands for on this system, if any. */
export function commandFor(e: KeyboardEvent): Command | undefined {
  if (e.shiftKey) return;
  const held = [e.metaKey && "meta", e.ctrlKey && "ctrl", e.altKey && "alt"].filter(Boolean).join("+");
  if (!held) return PLAIN[e.key];
  if (held === (MAC ? "meta" : "ctrl") && e.key.toLowerCase() === "r") return "rescan";
  if (held === (MAC ? "meta" : "alt")) return GO[e.key];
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

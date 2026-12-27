import { Menu, MenuItem, PredefinedMenuItem, Submenu } from "@tauri-apps/api/menu";
import { useEffect, useLayoutEffect, useRef } from "react";
import { inTurn } from "./menuQueue";
import { MAC, type Command } from "./system";

/** What the menu bar can start, and whether it makes sense right now. */
export type Available = Partial<Record<Command, boolean>>;

const items = new Map<Command, MenuItem>();
const enabled = new Map<Command, boolean>();
let run: ((command: Command) => void) | null = null;

async function item(command: Command, text: string, accelerator?: string) {
  const made = await MenuItem.new({ text, accelerator, enabled: false, action: () => run?.(command) });
  items.set(command, made);
  return made;
}

const separator = () => PredefinedMenuItem.new({ item: "Separator" });

/**
 * Adds Stana's commands to the menus macOS apps have anyway. The page sees every
 * key first, so a shortcut it handled does not start the menu entry as well.
 */
async function build() {
  const bar = await Menu.default();
  const menus = await bar.items();
  const menu = async (name: string) => {
    for (const m of menus) if (m instanceof Submenu && (await m.text()) === name) return m;
    throw new Error(`There is no ${name} menu`);
  };
  // Not prepend, which would add the entries in reverse.
  await (await menu("File")).insert(
    [
      await item("preview", "Quick Look", "Cmd+Y"),
      await item("reveal", "Show in Finder"),
      await item("pick", "Pick or Unpick for Removal", "Cmd+Backspace"),
      await separator(),
      await item("rescan", "Scan Again", "Cmd+R"),
      await separator(),
    ],
    0,
  );
  await (await menu("Edit")).append([await separator(), await item("find", "Search", "Cmd+F")]);
  const view = await menu("View");
  await view.insert(
    [
      await item("contents", "Contents"),
      await item("largest", "Largest Files", "Cmd+L"),
      await item("cleanup", "Clean Up"),
      await separator(),
    ],
    0,
  );
  const go = await Submenu.new({
    text: "Go",
    items: [
      await item("back", "Back", "Cmd+ArrowLeft"),
      await item("forward", "Forward", "Cmd+ArrowRight"),
      await item("up", "Enclosing Folder", "Cmd+ArrowUp"),
      await item("open", "Open", "Cmd+ArrowDown"),
      await separator(),
      await item("disks", "Disks"),
    ],
  });
  await bar.insert(go, menus.findIndex((m) => m.id === view.id) + 1);
  await bar.setAsAppMenu();
}

if (MAC) inTurn(build).catch(console.error);

/** In one go, so that an earlier state never overwrites a later one. */
const enable = (available: Available) =>
  inTurn(async () => {
    for (const [command, made] of items) {
      const now = available[command] ?? false;
      if (enabled.get(command) === now) continue;
      enabled.set(command, now);
      await made.setEnabled(now);
    }
  });

/** Connects the menu bar on macOS while the calling component is shown. */
export function useMenuBar(available: Available, perform: (command: Command) => void) {
  const latest = useRef(perform);
  useLayoutEffect(() => {
    latest.current = perform;
  });

  const key = JSON.stringify(available);
  useEffect(() => {
    if (MAC) enable(JSON.parse(key)).catch(console.error);
  }, [key]);

  useEffect(() => {
    if (!MAC) return;
    run = (command) => latest.current(command);
    return () => {
      run = null;
      enable({}).catch(console.error);
    };
  }, []);
}

import { Menu, type MenuOptions } from "@tauri-apps/api/menu";
import type { Match } from "./api";
import { inTurn } from "./menuQueue";
import { FILE_MANAGER, MAC } from "./system";

export interface Actions {
  /** Left out where it would lead nowhere new. */
  open?(): void;
  preview(): void;
  reveal(): void;
  copyPath(): void;
  pick(): void;
}

// Menus on macOS capitalize each word.
const TEXT = MAC
  ? {
      open: "Open",
      goTo: "Go to Enclosing Folder",
      copy: "Copy Path",
      pick: "Pick for Removal",
      unpick: "Don’t Remove",
    }
  : { open: "Open", goTo: "Go to containing folder", copy: "Copy path", pick: "Pick for removal", unpick: "Don’t remove" };

let last: Menu | undefined;

/** Shows the system's own context menu for `item` at the pointer. */
export async function showMenu(item: Match, picked: boolean, blocked: boolean, actions: Actions) {
  const items: MenuOptions["items"] = [
    ...(actions.open ? [{ text: item.isDir ? TEXT.open : TEXT.goTo, action: actions.open }] : []),
    ...(MAC ? [{ text: "Quick Look", accelerator: "Space", action: actions.preview }] : []),
    { text: `Show in ${FILE_MANAGER}`, action: actions.reveal },
    { text: TEXT.copy, action: actions.copyPath },
    { item: "Separator" },
    {
      text: picked ? TEXT.unpick : TEXT.pick,
      enabled: !blocked,
      accelerator: MAC ? "Cmd+Backspace" : undefined,
      action: actions.pick,
    },
  ];
  await inTurn(async () => {
    const menu = await Menu.new({ items });
    // Only now, because a chosen action can still arrive after its menu has closed.
    await last?.close();
    last = menu;
    // Ends when the menu closes.
    await menu.popup();
  });
}

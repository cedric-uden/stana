import { Channel, invoke } from "@tauri-apps/api/core";

export interface Volume {
  name: string;
  mount: string;
  fileSystem: string;
  total: number;
  free: number;
  isSystem: boolean;
  diskId: string;
  diskName: string;
  diskSize: number;
  internal: boolean;
}

export interface Arc {
  /** null for the "smaller items" group */
  id: number | null;
  name: string;
  size: number;
  depth: number;
  /** fractions of the full circle */
  start: number;
  end: number;
  branch: number | null;
  isDir: boolean;
}

export interface Child {
  id: number;
  name: string;
  path: string;
  /** Needed by the system, the account or an app, so it cannot be trashed. */
  protected: boolean;
  size: number;
  files: number;
  branch: number | null;
  isDir: boolean;
}

export interface View {
  id: number;
  size: number;
  files: number;
  path: { id: number; name: string }[];
  arcs: Arc[];
  children: Child[];
  unlistedCount: number;
  unlistedSize: number;
}

/** An entry found anywhere below the searched folder. */
export interface Match extends Child {
  /** Ids of all folders above it. */
  parents: number[];
  /** The folders between the searched one and this entry. */
  location: string;
}

export interface Matches {
  items: Match[];
  total: number;
}

export type Topic = "projects" | "packages" | "xcode" | "caches" | "installers";

export interface Suggestion extends Match {
  /** When something in the project last changed, in milliseconds since 1970. */
  lastUsed: number | null;
}

export interface Group {
  topic: Topic;
  /** Of all items, including those not listed. */
  size: number;
  total: number;
  items: Suggestion[];
}

export interface Progress {
  files: number;
  bytes: number;
}

export interface TrashReport {
  trashed: number[];
  failed: { id: number; path: string; reason: string }[];
}

export interface Summary {
  /** As it was at the time of the scan. */
  volume: Volume;
  size: number;
  unreadable: number;
  /** In milliseconds since 1970. */
  scannedAt: number;
}

export const listVolumes = () => invoke<Volume[]>("list_volumes");
export const cancelScan = () => invoke<void>("cancel_scan");
export const getView = (id: number) => invoke<View>("get_view", { id });
/** An empty query matches every name. */
export const search = (folder: number, query: string, filesOnly: boolean) =>
  invoke<Matches>("search", { folder, query, filesOnly });
/** Spots in the whole scan that are safe to clear. `chart` is the folder the chart shows. */
export const suggestCleanup = (chart: number) => invoke<Group[]>("suggest_cleanup", { chart });
/** Details of any entry, such as one that only the chart shows. */
export const getItem = (id: number) => invoke<Match>("get_item", { id });
export const copyPath = (id: number) => invoke<void>("copy_path", { id });
export const reveal = (id: number) => invoke<void>("reveal", { id });
/** Previews an item with Quick Look, on macOS only. Closing returns whether it was open. */
export const quickLook = (action: "toggle" | "update" | "close", id: number | null = null) =>
  invoke<boolean>("quick_look", { id, action });
export const moveToTrash = (items: { id: number; path: string }[]) =>
  invoke<TrashReport>("move_to_trash", { items: items.map(({ id, path }) => ({ id, path })) });
export const openTrash = () => invoke<void>("open_trash");
export const hasFullAccess = () => invoke<boolean>("has_full_access");
export const openAccessSettings = () => invoke<void>("open_access_settings");

/** Brings back the last scan. Resolves to null if there is none, or its disk is not connected. */
export const restoreScan = () => invoke<Summary | null>("restore_scan");

/** Resolves to null when cancelled. */
export function startScan(volume: Volume, onProgress: (p: Progress) => void) {
  return invoke<Summary | null>("start_scan", {
    volume,
    onProgress: new Channel<Progress>(onProgress),
  });
}

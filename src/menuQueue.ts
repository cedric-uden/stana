let last: Promise<unknown> = Promise.resolve();

/**
 * Runs one use of the menu API after the other. Tauri locks all menus while a
 * context menu is open, and changing another menu then freezes the app for good.
 */
export function inTurn<T>(use: () => Promise<T>): Promise<T> {
  const result = last.then(use);
  last = result.catch(() => {});
  return result;
}

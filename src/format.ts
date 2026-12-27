const UNITS = ["bytes", "KB", "MB", "GB", "TB", "PB"];

/** Decimal units, like Finder. */
export function bytes(n: number): string {
  let unit = 0;
  while (n >= 999.5 && unit < UNITS.length - 1) {
    n /= 1000;
    unit++;
  }
  const digits = unit < 2 || n >= 100 ? 0 : n >= 10 ? 1 : 2;
  return `${n.toFixed(digits)} ${UNITS[unit]}`;
}

export function percent(share: number): string {
  if (share > 0 && share < 0.001) return "<0.1%";
  return `${(share * 100).toFixed(share < 0.1 ? 1 : 0)}%`;
}

export const count = (n: number, noun: string) => `${n.toLocaleString()} ${noun}${n === 1 ? "" : "s"}`;

/** Leaves out the first folders of a long path, because the closest ones say the most. */
export function shortPath(path: string, separator: string, max = 30): string {
  const folders = path.split(separator);
  let from = 0;
  while (from < folders.length - 1 && folders.slice(from).join(separator).length > max) from++;
  return (from > 0 ? `…${separator}` : "") + folders.slice(from).join(separator);
}

/** For example "today" or "5 months ago". */
export function ago(time: number): string {
  const days = Math.max(0, Math.floor((Date.now() - time) / 86_400_000));
  if (days === 0) return "today";
  if (days < 60) return `${count(days, "day")} ago`;
  if (days < 730) return `${count(Math.floor(days / 30.4), "month")} ago`;
  return `${count(Math.floor(days / 365), "year")} ago`;
}

/** For example "27 Dec 2026, 14:05", the way the system writes it. */
export const dateTime = (time: number) =>
  new Date(time).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });

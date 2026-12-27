/** What this operating system calls things. */
const windows = navigator.userAgent.includes("Windows");

export const FILE_MANAGER = windows ? "Explorer" : "Finder";
export const TRASH = windows ? "Recycle Bin" : "Trash";

import { useEffect, useState } from "react";
import * as api from "./api";
import type { Group, View } from "./api";

/** Cleanup suggestions, or null while they are not wanted or still loading. */
export function useCleanup(view: View, wanted: boolean, onError: (e: unknown) => void) {
  const [groups, setGroups] = useState<Group[] | null>(null);

  // `view` is a new object after every change of the tree, so suggestions never go stale.
  useEffect(() => {
    if (!wanted) return setGroups(null);
    let current = true;
    api.suggestCleanup(view.id).then(
      (found) => current && setGroups(found),
      (e) => current && onError(e),
    );
    return () => {
      current = false;
    };
  }, [view, wanted, onError]);

  return wanted ? groups : null;
}

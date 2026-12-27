import { useEffect, useState } from "react";
import * as api from "./api";
import type { Match, View } from "./api";

interface Results {
  /** Changes when the list is a different one, not when it is only refreshed. */
  key: string;
  query: string;
  items: Match[];
  total: number;
}

/** Results below the current folder, or null while neither a query nor the largest files are wanted. */
export function useSearch(view: View, query: string, largest: boolean, onError: (e: unknown) => void) {
  const [results, setResults] = useState<Results | null>(null);
  const wanted = largest || query !== "";

  // `view` is a new object after every change of the tree, so results never go stale.
  useEffect(() => {
    if (!wanted) return setResults(null);
    let current = true;
    const timer = setTimeout(
      async () => {
        try {
          const found = await api.search(view.id, query, largest);
          if (current) setResults({ ...found, query, key: JSON.stringify([view.id, query, largest]) });
        } catch (e) {
          if (current) onError(e);
        }
      },
      // Wait for a pause in typing.
      query ? 120 : 0,
    );
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [view, query, largest, wanted, onError]);

  return wanted ? results : null;
}

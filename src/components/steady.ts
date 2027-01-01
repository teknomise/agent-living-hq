// Two guards for decision buttons whose list can change under the pointer. They come after the real
// protection: the request id, the attempt and the server's command ledger.
import { useEffect, useState, type MouseEvent } from 'react';

/** True from the render that shows a changed list, for a short while. */
export function useUnsteady(listed: string, ms = 600): boolean {
  const [settled, setSettled] = useState(listed);
  useEffect(() => {
    if (settled === listed) return;
    const timer = window.setTimeout(() => setSettled(listed), ms);
    return () => window.clearTimeout(timer);
  }, [listed, settled, ms]);
  return settled !== listed;
}

/** The second click of a double click decides nothing, whatever now lies under it. A key does. */
export const oneClick = (decide: () => void) => (event: MouseEvent) => {
  if (event.detail <= 1) decide();
};

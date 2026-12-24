import { useEffect, useState } from 'react';
import { api, type ServerResources } from './api';

/** Room on the server, asked for only while somebody looks at it. null = not known (yet). */
export function useCapacity(everyMs = 10_000): ServerResources | null {
  const [state, setState] = useState<ServerResources | null>(null);
  useEffect(() => {
    let closed = false;
    const ask = () =>
      api.resources().then(
        (r) => !closed && setState(r),
        () => !closed && setState(null),
      );
    void ask();
    const timer = window.setInterval(() => void ask(), everyMs);
    return () => {
      closed = true;
      window.clearInterval(timer);
    };
  }, [everyMs]);
  return state;
}

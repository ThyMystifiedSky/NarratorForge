import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";

/** Keeps cached queries fresh from the server's event stream. */
export function useLiveEvents(): boolean {
  const client = useQueryClient();
  const [connected, setConnected] = useState(true);

  useEffect(() => {
    if (typeof EventSource === "undefined") return;
    const source = new EventSource("/api/events");
    let pending: ReturnType<typeof setTimeout> | undefined;
    const refresh = () => {
      // Progress events arrive quickly; refetch at most a few times per second.
      pending ??= setTimeout(() => {
        pending = undefined;
        for (const key of ["jobs", "job", "dashboard", "generations", "models", "providers", "library", "datasets", "training", "productions", "series", "characters", "quotes"]) {
          void client.invalidateQueries({ queryKey: [key] });
        }
      }, 300);
    };
    source.onopen = () => {
      setConnected(true);
      refresh();
    };
    source.onerror = () => setConnected(false);
    source.onmessage = (message: MessageEvent<string>) => {
      if (!message.data.includes('"type":"worker_log"')) refresh();
    };
    source.addEventListener("resync", refresh);
    return () => {
      source.close();
      clearTimeout(pending);
    };
  }, [client]);

  return connected;
}

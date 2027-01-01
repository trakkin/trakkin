import { getStreamLogsUrl, type LogEntry } from "#/lib/api/generated/client.ts";
import { serverHref } from "#/lib/api/paths.ts";

type LogStreamHandlers = {
  onentry: (entry: LogEntry) => void;
  onerror?: () => void;
  onopen?: () => void;
  onreset?: () => void;
};

export function streamLogs(after: string | undefined, handlers: LogStreamHandlers): () => void {
  const source = new EventSource(serverHref(getStreamLogsUrl({ after })));

  source.addEventListener("log", (event) => {
    try {
      handlers.onentry(JSON.parse(event.data) as LogEntry);
    } catch {
      handlers.onreset?.();
    }
  });
  source.addEventListener("reset", () => handlers.onreset?.());
  source.addEventListener("open", () => handlers.onopen?.());
  source.addEventListener("error", () => handlers.onerror?.());

  return () => source.close();
}

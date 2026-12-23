import * as Api from "#/lib/api/generated/client.ts";
import { serverHref } from "#/lib/api/paths.ts";

export type LogEntry = Api.LogEntryResponse;

type LogStreamHandlers = {
  onEntry: (entry: LogEntry) => void;
  onError?: () => void;
  onOpen?: () => void;
  onReset?: () => void;
};

export function streamLogs(after: string | undefined, handlers: LogStreamHandlers): () => void {
  const source = new EventSource(serverHref(Api.getStreamLogsUrl({ after })));

  source.addEventListener("log", (event) => {
    try {
      handlers.onEntry(JSON.parse(event.data) as LogEntry);
    } catch {
      handlers.onReset?.();
    }
  });
  source.addEventListener("reset", () => handlers.onReset?.());
  source.addEventListener("open", () => handlers.onOpen?.());
  source.addEventListener("error", () => handlers.onError?.());

  return () => source.close();
}

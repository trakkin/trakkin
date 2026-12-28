import { ApiRequestError } from "#/lib/api/client.ts";

export async function pollTask<Task extends { id: string }>(
  initial: Task,
  fetchTask: (id: string, signal: AbortSignal) => Promise<Task>,
  options: {
    interval: number;
    finished: (task: Task) => boolean;
    signal: AbortSignal;
    onProgress?: (task: Task) => void;
  },
): Promise<Task> {
  const { interval, finished, signal, onProgress } = options;
  let current = initial;
  for (;;) {
    signal.throwIfAborted();
    onProgress?.(current);
    if (finished(current)) return current;
    await abortableDelay(interval, signal);
    for (let failures = 0; ; failures++) {
      try {
        current = await fetchTask(initial.id, signal);
        break;
      } catch (cause) {
        signal.throwIfAborted();
        const temporary = cause instanceof TypeError || (cause instanceof ApiRequestError && cause.status >= 500);
        if (!temporary || failures >= 3) throw cause;
        await abortableDelay(1000 * 2 ** failures, signal);
      }
    }
  }
}

export function abortableDelay(milliseconds: number, signal: AbortSignal): Promise<void> {
  return new Promise((resolve, reject) => {
    if (signal.aborted) {
      reject(signal.reason);
      return;
    }
    const onAbort = () => {
      clearTimeout(timeout);
      reject(signal.reason);
    };
    const timeout = setTimeout(() => {
      signal.removeEventListener("abort", onAbort);
      resolve();
    }, milliseconds);
    signal.addEventListener("abort", onAbort, { once: true });
  });
}

import type { AuthenticationStep } from "#/lib/api/generated/client.ts";

export function authenticationPolling(signal: AbortSignal, poll: () => void) {
  let timer: ReturnType<typeof setTimeout> | undefined;
  function clear() {
    if (timer !== undefined) clearTimeout(timer);
    timer = undefined;
  }
  signal.addEventListener("abort", clear, { once: true });
  return {
    clear,
    schedule(step: AuthenticationStep) {
      clear();
      if (signal.aborted || step.status !== "waiting" || (step.prompt?.fields.length ?? 0) > 0) return;
      // Longer delays overflow the browser's signed 32-bit timer and trigger an immediate retry.
      const delay = Math.min(2_147_483_647, Math.max(200, step.retryAfterMilliseconds ?? 1_500));
      timer = setTimeout(() => {
        timer = undefined;
        if (!signal.aborted) poll();
      }, delay);
    },
  };
}

export function mergePrompt(current: AuthenticationStep, next: AuthenticationStep): AuthenticationStep {
  return next.status === "waiting" && !next.prompt ? { ...next, prompt: current.prompt } : next;
}

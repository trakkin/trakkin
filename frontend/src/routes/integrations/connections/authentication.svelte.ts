import { ApiRequestError, getErrorMessage } from "#/lib/api/client.ts";
import type { AdapterField, AuthenticationStep } from "#/lib/api/connections.ts";
import { cancelAuthentication, continueAuthentication, startAuthentication } from "#/lib/api/generated/client.ts";
import { authenticationPolling, mergePrompt } from "#/routes/integrations/connections/authentication-polling.ts";
import { authenticationInput, type FieldDrafts } from "#/routes/integrations/connections/fields.ts";

type SessionOptions = {
  connectionId: string;
  signal: AbortSignal;
  saving: () => boolean;
  onMessage: (message: string) => void;
  onComplete: () => Promise<void>;
};

export function authenticationSession({ connectionId, signal, saving, onMessage, onComplete }: SessionOptions) {
  let step = $state<AuthenticationStep>();
  let drafts = $state<FieldDrafts>({});
  let missing = $state<string[]>([]);
  let busy = $state(false);
  let cancelling = $state(false);
  let cancelAfterRequest = $state<string>();
  let revision = 0;
  const polling = authenticationPolling(signal, () => void advance(true));

  function resetDrafts() {
    revision += 1;
    drafts = {};
    missing = [];
  }

  function reset() {
    polling.clear();
    cancelAfterRequest = undefined;
    step = undefined;
    resetDrafts();
  }

  function update(key: string, value: string) {
    revision += 1;
    drafts = { ...drafts, [key]: value };
    missing = missing.filter((candidate) => candidate !== key);
  }

  function inputs(fields: AdapterField[]) {
    const result = authenticationInput(fields, drafts);
    missing = result.missing;
    return result.value;
  }

  async function receive(next: AuthenticationStep, submitted: number) {
    if (signal.aborted) return;
    if (submitted === revision) resetDrafts();
    step = next;
    polling.schedule(next);
    if (next.status === "completed") await onComplete();
  }

  function failed(cause: unknown, current?: AuthenticationStep) {
    if (signal.aborted || step !== current) return;
    if (
      current &&
      cause instanceof ApiRequestError &&
      ["authentication_session_unavailable", "authentication_not_active", "authentication_not_found"].includes(
        cause.code,
      )
    ) {
      reset();
      onMessage("This sign-in session is no longer available. Select Connect to start again.");
      return;
    }
    onMessage(getErrorMessage(cause, "The connection operation failed"));
    if (current) polling.schedule(current);
  }

  function finish() {
    busy = false;
    const requested = cancelAfterRequest;
    cancelAfterRequest = undefined;
    if (requested && requested === step?.id && !signal.aborted) void cancel();
  }

  async function start(method: string, fields: AdapterField[], configure: () => Promise<boolean>) {
    if (busy || saving() || signal.aborted) return;
    onMessage("");
    busy = true;
    try {
      const values = inputs(fields);
      const submitted = revision;
      if (!values || !(await configure()) || signal.aborted) return;
      const next = await startAuthentication(connectionId, { method, values }, { signal });
      await receive(next, submitted);
    } catch (cause) {
      failed(cause);
    } finally {
      finish();
    }
  }

  async function advance(automatic = false) {
    const current = step;
    if (!current || signal.aborted || !["waiting", "inputRequired"].includes(current.status)) return;
    if (busy || saving()) {
      if (automatic) polling.schedule(current);
      return;
    }
    if (!automatic) onMessage("");
    busy = true;
    try {
      const values = automatic ? [] : inputs(current.prompt?.fields ?? []);
      if (!values) return;
      polling.clear();
      const submitted = revision;
      const next = await continueAuthentication(connectionId, current.id, { values }, { signal });
      await receive(mergePrompt(current, next), submitted);
    } catch (cause) {
      failed(cause, current);
    } finally {
      finish();
    }
  }

  async function cancel() {
    const current = step;
    if (!current || cancelling || signal.aborted || !["waiting", "inputRequired"].includes(current.status)) return;
    polling.clear();
    if (busy) {
      cancelAfterRequest = current.id;
      return;
    }
    cancelling = true;
    busy = true;
    onMessage("");
    try {
      const next = await cancelAuthentication(connectionId, current.id, { signal });
      if (!signal.aborted) step = next;
    } catch (cause) {
      failed(cause, current);
    } finally {
      cancelling = false;
      finish();
    }
  }

  return {
    get step() {
      return step;
    },
    get busy() {
      return busy;
    },
    get cancelling() {
      return cancelling || Boolean(cancelAfterRequest);
    },
    get drafts() {
      return drafts;
    },
    get missing() {
      return missing;
    },
    update,
    resetDrafts,
    reset,
    start,
    advance,
    cancel,
  };
}

import { getErrorMessage } from "#/lib/api/client.ts";
import type { Connection, ConnectionDirectoryEntry, ConnectionInspection } from "#/lib/api/connections.ts";
import { inspectConnection, reconfigureConnection } from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import { authenticationSession } from "#/routes/integrations/connections/authentication.svelte.ts";
import {
  configurationInput,
  type FieldDrafts,
  fieldValue,
  inspectionDrafts,
} from "#/routes/integrations/connections/fields.ts";

type SettingsOptions = {
  connection: () => ConnectionDirectoryEntry;
  signal: AbortSignal;
  /** Finds the libraries and then refreshes the settings. */
  discover: (revision?: number) => Promise<void>;
  onconfigured: (connection: Connection) => void;
  onmessage: (message: string) => void;
};

export type ConnectionSettingsState = ReturnType<typeof connectionSettings>;

/** What a connection is configured with and how it signs in. Signing in saves the configuration first. */
export function connectionSettings({ connection, signal, discover, onconfigured, onmessage }: SettingsOptions) {
  const request = latestRequest();
  let inspection = $state<ConnectionInspection>();
  let drafts = $state<FieldDrafts>({});
  let missing = $state<string[]>([]);
  let methodKey = $state("");
  let loading = $state(false);
  let error = $state("");
  let busy = $state(false);
  let saved = $state(false);
  /** Increased by every edit, so that an answer doesn't replace what was typed after its request. */
  let revision = 0;
  const method = $derived(inspection?.authenticationMethods.find(({ key }) => key === methodKey));
  const auth = authenticationSession({
    connectionId: connection().id,
    signal,
    saving: () => busy,
    onmessage,
    oncomplete: () => discover(),
  });
  const signInPending = $derived(
    !!inspection?.authenticationMethods.length &&
      !inspection.configuredSecretKeys.length &&
      auth.step?.status !== "completed",
  );
  const dirty = $derived.by(() => {
    if (!inspection) return false;
    const initial = inspectionDrafts(inspection);
    return inspection.fields.some((field) => fieldValue(field, drafts, true) !== fieldValue(field, initial, true));
  });

  async function refresh(expected = revision) {
    const current = request.start(signal);
    if (current.aborted) return;
    loading = true;
    error = "";
    try {
      const next = await inspectConnection(connection().id, { signal: current });
      if (current.aborted) return;
      inspection = next;
      if (expected === revision) drafts = inspectionDrafts(next);
      if (!next.authenticationMethods.some(({ key }) => key === methodKey))
        methodKey = next.authenticationMethods[0]?.key ?? "";
      return next;
    } catch (cause) {
      if (!current.aborted) error = getErrorMessage(cause, "Couldn't load connection settings.");
    } finally {
      if (!current.aborted) loading = false;
    }
  }

  function update(key: string, value: string) {
    revision++;
    drafts = { ...drafts, [key]: value };
    missing = missing.filter((candidate) => candidate !== key);
    saved = false;
  }

  function reset() {
    revision++;
    drafts = inspection ? inspectionDrafts(inspection) : {};
    missing = [];
  }

  function input() {
    if (!inspection) return;
    const result = configurationInput(inspection, drafts);
    missing = result.missing;
    return result.value;
  }

  async function save() {
    if (!inspection || busy || auth.busy) return;
    onmessage("");
    try {
      const values = input();
      if (!values) return;
      const submitted = revision;
      busy = true;
      const updated = await reconfigureConnection(connection().id, values, { signal });
      if (signal.aborted) return;
      auth.reset();
      onconfigured(updated);
      saved = true;
      const next = await refresh(submitted);
      if (next && !signInPending && !next.fieldProblems.length) await discover(submitted);
    } catch (cause) {
      if (!signal.aborted) onmessage(getErrorMessage(cause, "Couldn't update the connection."));
    } finally {
      busy = false;
    }
  }

  function signIn() {
    if (!method || !inspection) return;
    return auth.start(method.key, method.fields, async () => {
      if (!inspection) return false;
      if (!inspection.fields.length) return true;
      const values = input();
      if (!values) return false;
      const submitted = revision;
      const updated = await reconfigureConnection(connection().id, values, { signal });
      if (signal.aborted) return false;
      onconfigured(updated);
      const { fields, configuredSecretKeys } = inspection;
      inspection = {
        ...inspection,
        configuredSecretKeys: [
          ...new Set([...configuredSecretKeys, ...values.secretPatches.map((patch) => patch.key)]),
        ],
      };
      if (submitted === revision) {
        drafts = Object.fromEntries(
          Object.entries(drafts).filter(([key]) => !fields.some((field) => field.key === key && field.secret)),
        );
      }
      return true;
    });
  }

  return {
    get inspection() {
      return inspection;
    },
    get drafts() {
      return drafts;
    },
    get missing() {
      return missing;
    },
    get method() {
      return method;
    },
    get loading() {
      return loading;
    },
    get error() {
      return error;
    },
    get busy() {
      return busy;
    },
    get saved() {
      return saved;
    },
    /** True as well for a new connection, where saving the defaults is the setup. */
    get dirty() {
      return dirty || connection().status === "pending";
    },
    get signInPending() {
      return signInPending;
    },
    get revision() {
      return revision;
    },
    auth,
    refresh,
    update,
    reset,
    save,
    signIn,
    selectMethod(key: string) {
      methodKey = key;
      auth.resetDrafts();
    },
  };
}

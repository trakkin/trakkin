import { getErrorMessage } from "$/lib/api/client";
import {
  inspectProviderRelease,
  installProvider,
  type ProviderReleaseInspectionResponse,
  type ProviderSourceResponse,
} from "$/lib/api/generated/client";
import { latestRequest } from "$/lib/api/latest-request";

export function providerReleaseWorkflow(getSources: () => ProviderSourceResponse[], lifetime: AbortSignal) {
  const inspectionRequest = latestRequest();
  let sourceId = $state("");
  let providerId = $state("");
  let version = $state("");
  let inspection = $state<ProviderReleaseInspectionResponse>();
  let loading = $state(false);
  let error = $state("");
  const open = $derived(Boolean(sourceId && providerId));
  const source = $derived(getSources().find((entry) => entry.id === sourceId));
  const available = $derived(source?.availableProviders.find((provider) => provider.providerId === providerId));
  const revoked = $derived(Boolean(source?.revokedAt));
  const versions = $derived(available?.versions ?? []);

  function close() {
    inspectionRequest.cancel();
    sourceId = "";
    providerId = "";
    version = "";
    inspection = undefined;
    loading = false;
    error = "";
  }

  function synchronize() {
    if (!open) return;
    if (!available || !versions.includes(version)) close();
  }

  function review(source: string, provider: string, preferredVersion: string) {
    sourceId = source;
    providerId = provider;
    if (!available) return close();
    if (preferredVersion && !versions.includes(preferredVersion)) return close();
    selectVersion(preferredVersion || versions[0] || "");
  }

  function selectVersion(value: string) {
    version = value;
    void inspect();
  }

  async function inspect() {
    const signal = inspectionRequest.start(lifetime);
    inspection = undefined;
    error = "";
    loading = open && Boolean(version);
    if (!loading) return;
    try {
      const release = await inspectProviderRelease(sourceId, providerId, version, { signal });
      if (signal.aborted) return;
      if (release.providerId !== providerId || release.version !== version)
        throw new Error("The inspected release does not match the selected provider and version.");
      inspection = release;
    } catch (cause) {
      if (!signal.aborted) error = getErrorMessage(cause, "Provider release could not be inspected");
    } finally {
      if (!signal.aborted) loading = false;
    }
  }

  const disabled = $derived(inspection?.compatibility !== "compatible" || revoked);

  function reviewedMutation() {
    if (!inspection || disabled) return;
    const reviewed = inspection;
    const selected = { sourceId, providerId, version, indexDigest: reviewed.indexDigest };
    return async (signal: AbortSignal) => {
      const added = await installProvider(selected, { signal });
      if (!signal.aborted && inspection === reviewed) close();
      return added;
    };
  }

  return {
    get open() {
      return open;
    },
    get source() {
      return source;
    },
    get providerId() {
      return providerId;
    },
    get revoked() {
      return revoked;
    },
    get version() {
      return version;
    },
    get versions() {
      return versions;
    },
    get inspection() {
      return inspection;
    },
    get loading() {
      return loading;
    },
    get error() {
      return error;
    },
    get disabled() {
      return disabled;
    },
    selectVersion,
    inspect,
    review,
    close,
    synchronize,
    reviewedMutation,
  };
}

import { getErrorMessage } from "#/lib/api/client.ts";
import {
  changeProviderRelease,
  inspectProviderRelease,
  installProvider,
  type ProviderReleaseInspectionResponse,
  type ProviderResponse,
  type ProviderSourceResponse,
  type ProviderUpdatePolicy,
} from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";

export function providerReleaseWorkflow(
  getSources: () => ProviderSourceResponse[],
  getProviders: () => ProviderResponse[],
  lifetime: AbortSignal,
) {
  const inspectionRequest = latestRequest();
  let sourceId = $state("");
  let providerId = $state("");
  let version = $state("");
  let policy = $state<ProviderUpdatePolicy>("manual");
  let inspection = $state<ProviderReleaseInspectionResponse>();
  let loading = $state(false);
  let error = $state("");
  const open = $derived(Boolean(sourceId && providerId));
  const source = $derived(getSources().find((entry) => entry.id === sourceId));
  const available = $derived(source?.availableProviders.find((provider) => provider.providerId === providerId));
  const revoked = $derived(Boolean(source?.revokedAt));
  const verified = $derived(Boolean(inspection?.publisher && !inspection.verificationError));
  const versions = $derived(available?.versions ?? []);
  const installed = $derived(getProviders().find((provider) => provider.providerId === providerId));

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
    policy = "manual";
    error = "";
    loading = open && Boolean(version);
    if (!loading) return;
    try {
      const release = await inspectProviderRelease(sourceId, providerId, version, { signal });
      if (signal.aborted) return;
      if (release.providerId !== providerId || release.version !== version)
        throw new Error("The inspected release does not match the selected provider and version.");
      inspection = release;
      if (verified) policy = "automatic";
    } catch (cause) {
      if (!signal.aborted) error = getErrorMessage(cause, "Provider release could not be inspected");
    } finally {
      if (!signal.aborted) loading = false;
    }
  }

  const alreadyInstalled = $derived(
    Boolean(
      installed && inspection && installed.version === version && installed.indexDigest === inspection.indexDigest,
    ),
  );
  const newer = $derived(
    Boolean(installed && versions.includes(version)) &&
      versions.indexOf(version) < versions.indexOf(installed?.version ?? ""),
  );
  const action = $derived.by(() => {
    if (!installed) return "Install provider";
    if (alreadyInstalled) return "Installed";
    if (installed.version === version) return "Replace provider";
    return newer ? "Update provider" : `Switch to v${version}`;
  });
  const pendingKey = $derived(installed ? `provider:${installed.providerId}` : "provider:install");

  const disabled = $derived(
    inspection?.compatibility !== "compatible" ||
      Boolean(inspection?.verificationError) ||
      alreadyInstalled ||
      installed?.updatePolicy === "pinned" ||
      revoked,
  );

  function reviewedMutation() {
    if (!inspection || disabled) return;
    const reviewed = inspection;
    const digest = reviewed.indexDigest;
    const selected = { sourceId, providerId, version, indexDigest: digest, updatePolicy: policy };
    const replacing = Boolean(installed);
    return async (signal: AbortSignal) => {
      let added: ProviderResponse | undefined;
      if (replacing)
        await changeProviderRelease(
          selected.providerId,
          { version: selected.version, indexDigest: digest },
          { signal },
        );
      else added = await installProvider(selected, { signal });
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
    get verified() {
      return verified;
    },
    get version() {
      return version;
    },
    get versions() {
      return versions;
    },
    get policy() {
      return policy;
    },
    set policy(value) {
      if (!inspection || (value === "automatic" && !verified)) return;
      policy = value;
    },
    get inspection() {
      return inspection;
    },
    get installed() {
      return installed;
    },
    get newer() {
      return newer;
    },
    get loading() {
      return loading;
    },
    get error() {
      return error;
    },
    get action() {
      return action;
    },
    get disabled() {
      return disabled;
    },
    get pendingKey() {
      return pendingKey;
    },
    selectVersion,
    inspect,
    review,
    close,
    synchronize,
    reviewedMutation,
  };
}

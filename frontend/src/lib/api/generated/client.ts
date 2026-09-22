import { generatedFetch } from "../client.ts";
/**
 * Canonical base-10 integer string from -9223372036854775808 to 9223372036854775807.
 * @pattern ^(0|-?[1-9][0-9]{0,18})$
 */
export type Signed64 = string;

/**
 * Bytes encoded as lowercase hexadecimal, two digits per byte.
 * @pattern ^([0-9a-f]{2})*$
 */
export type HexBytes = string;

/**
 * A typed configuration value. Send integers and Unix millisecond timestamps as decimal strings. Send bytes as lowercase hex.
 */
export type ScalarValueDto =
  | {
      kind: "boolean";
      value: boolean;
    }
  | {
      kind: "integer";
      value: Signed64;
    }
  | {
      kind: "decimal";
      value: string;
    }
  | {
      kind: "text";
      value: string;
    }
  | {
      kind: "bytes";
      value: HexBytes;
    }
  | {
      kind: "timestampMilliseconds";
      value: Signed64;
    };

/**
 * A suggested value. Display the label but submit the typed value.
 */
export interface AdapterConfigurationOptionResponse {
  displayName: string;
  value: ScalarValueDto;
}

/**
 * The input type expected by the provider. For `timestamp`, use the `timestampMilliseconds` scalar variant.
 */
export type AdapterValueKindResponse = (typeof AdapterValueKindResponse)[keyof typeof AdapterValueKindResponse];

export const AdapterValueKindResponse = {
  text: "text",
  integer: "integer",
  decimal: "decimal",
  boolean: "boolean",
  timestamp: "timestamp",
  bytes: "bytes",
} as const;

/**
 * A provider-defined configuration field.
 */
export interface AdapterConfigurationFieldResponse {
  defaultValue?: null | ScalarValueDto;
  displayName: string;
  key: string;
  options: AdapterConfigurationOptionResponse[];
  optionsOnly: boolean;
  placeholder: string;
  required: boolean;
  secret: boolean;
  valueKind: AdapterValueKindResponse;
}

/**
 * Set one secret by supplying `value`. Omit `value` or send `null` to remove the secret.
 */
export interface AdapterSecretPatchRequest {
  key: string;
  value?: null | HexBytes;
}

/**
 * A secret field and its raw bytes, encoded as lowercase hex.
 */
export interface AdapterSecretRequest {
  key: string;
  value: HexBytes;
}

/**
 * A field key and a typed value matching the provider's field definition.
 */
export interface AdapterSettingRequest {
  key: string;
  value: ScalarValueDto;
}

/**
 * A saved, non-secret configuration value.
 */
export interface AdapterSettingResponse {
  key: string;
  value: ScalarValueDto;
}

/**
 * Trakkin follows one branch per source.
 */
export interface AddMappingSourceRequest {
  branch: string;
  displayName: string;
  repository: string;
}

/**
 * Identifies a tracking field. `progress` includes its axis.
 */
export type Field =
  | {
      kind: "completed";
    }
  | {
      axis: string;
      kind: "progress";
    };

/**
 * Permissions for one field on an item.
 */
export interface FieldProfile {
  field: Field;
  writable: boolean;
}

/**
 * Capabilities shared by items with the same `capabilityProfile` ID.
 */
export interface CapabilityProfile {
  creatable: boolean;
  fields: FieldProfile[];
  id: string;
}

/**
 * `pending` means setup is incomplete. A `ready` connection can be used to discover libraries.
 */
export type ConnectionStatusResponse = (typeof ConnectionStatusResponse)[keyof typeof ConnectionStatusResponse];

export const ConnectionStatusResponse = {
  pending: "pending",
  ready: "ready",
  unavailable: "unavailable",
} as const;

/**
 * A provider configuration. Secret values are never returned.
 */
export interface ConnectionResponse {
  createdAt: string;
  displayName: string;
  id: string;
  providerId: string;
  status: ConnectionStatusResponse;
  updatedAt: string;
}

/**
 * Whether discovery can reach the library, temporarily cannot reach it, or no longer lists it.
 */
export type SourceAvailabilityResponse = (typeof SourceAvailabilityResponse)[keyof typeof SourceAvailabilityResponse];

export const SourceAvailabilityResponse = {
  available: "available",
  unavailable: "unavailable",
  removed: "removed",
} as const;

/**
 * A name qualified by the vocabulary that defines it.
 */
export interface TermResponse {
  name: string;
  namespace: string;
}

/**
 * One library found on a provider account.
 */
export interface ConnectionSourceResponse {
  accountDisplayName: string;
  accountId: string;
  availability: SourceAvailabilityResponse;
  displayName: string;
  id: string;
  kind: TermResponse;
}

/**
 * A connection and the libraries found during discovery.
 */
export type ConnectionDirectoryResponse = ConnectionResponse & {
  sources: ConnectionSourceResponse[];
};

/**
 * The latest background discovery job for a connection. Its timestamps are Unix milliseconds.
 */
export interface ConnectionDiscovery {
  connectionId: string;
  createdAt: number;
  error?: string | null;
  finishedAt?: number | null;
  id: string;
  startedAt?: number | null;
  status: string;
  terminal: boolean;
}

/**
 * A validation problem with one request field.
 */
export interface FieldProblemResponse {
  code: string;
  message: string;
  path: string;
}

/**
 * The configuration reported by the installed provider.
 */
export interface ConnectionInspectionResponse {
  configuredSecretKeys: string[];
  fieldProblems: FieldProblemResponse[];
  fields: AdapterConfigurationFieldResponse[];
  settings: AdapterSettingResponse[];
}

/**
 * A progress field measured in native ticks. The counter and its extent use ticksPerUnit ticks per unit of the named mapping axis.
 */
export interface ProgressCounter {
  axis: string;
  field: string;
  reference: string;
  ticksPerUnit: number;
}

/**
 * A reference identifies a work. A selection identifies part of one. A counter ties progress to an axis.
 */
export type ContentAddress =
  | {
      kind: "reference";
      reference: string;
    }
  | {
      kind: "selection";
      selection: string;
    }
  | (ProgressCounter & {
      kind: "counter";
    });

/**
 * An item that the change was decided from.
 */
export interface Contributor {
  itemKey: string;
  source: string;
}

/**
 * The provider and initial configuration for a connection.
 */
export interface CreateConnectionRequest {
  displayName: string;
  providerId: string;
  secrets: AdapterSecretRequest[];
  settings: AdapterSettingRequest[];
}

/**
 * The known size of a sequence, measured along one axis.
 */
export interface Extent {
  axis: string;
  complete: boolean;
  count: number;
}

/**
 * A provider metadata value. Decimals are strings, bytes are hexadecimal and timestamps are Unix milliseconds.
 */
export type ScalarValue =
  | {
      kind: "boolean";
      value: boolean;
    }
  | {
      kind: "integer";
      value: number;
    }
  | {
      kind: "decimal";
      value: string;
    }
  | {
      kind: "text";
      value: string;
    }
  | {
      kind: "bytes";
      value: string;
    }
  | {
      kind: "timestamp_milliseconds";
      value: number;
    };

/**
 * A named provider attribute. A field can have several values, such as the genres of a film.
 */
export interface MetadataField {
  label: string;
  values: ScalarValue[];
}

/**
 * The value kind depends on the field.
 */
export type ItemValue =
  | {
      kind: "flag";
      value: boolean;
    }
  | {
      kind: "count";
      value: number;
    };

/**
 * A single observation or requested change.
 */
export interface FieldValue {
  changedAt?: number | null;
  field: Field;
  value: ItemValue;
}

/**
 * What the provider last reported for this item.
 */
export interface State {
  fields: FieldValue[];
  revision?: string | null;
  tracked: boolean;
}

/**
 * Provider attributes keyed by field name.
 */
export type ItemMetadata = { [key: string]: MetadataField };

/**
 * The last catalog observation of a provider item. A matching title alone does not identify the same content in another library.
 */
export interface Item {
  addresses: ContentAddress[];
  alternates: ContentAddress[];
  capabilityProfile: string;
  extents: Extent[];
  key: string;
  metadata: ItemMetadata;
  order: number[];
  parent?: string | null;
  state?: null | State;
  title: string;
}

/**
 * An item with enough information to navigate its position in the library.
 */
export interface Entry {
  hasChildren: boolean;
  item: Item;
}

/**
 * A relative delay. Add the nanoseconds to the whole seconds.
 */
export interface RetryAfterResponse {
  nanoseconds: number;
  seconds: Signed64;
}

/**
 * The provider's advice about another attempt. Check the outcome of a write before resending it.
 */
export interface RetryAdviceResponse {
  after?: null | RetryAfterResponse;
  retryable: boolean;
}

/**
 * A failed request. Use `code` to decide how to handle it and `message` to explain it to the user.
 */
export interface ErrorResponse {
  code: string;
  fieldProblems: FieldProblemResponse[];
  message: string;
  providerCode?: string | null;
  retry?: null | RetryAdviceResponse;
}

export interface LibraryResponse {
  id: string;
  name: string;
}

/**
 * A Git branch that Trakkin follows.
 */
export interface MappingSourceResponse {
  branch: string;
  checkedAt?: string | null;
  displayName: string;
  error?: string | null;
  id: string;
  mappingCount: number;
  repository: string;
  revision?: string | null;
}

/**
 * Guarantees the provider makes when accepting a write.
 */
export interface MutationContract {
  atomic: boolean;
  checksRevision: boolean;
  deduplicatesOperations: boolean;
}

/**
 * An OpenAPI document with paths and component schemas for this build.
 */
export interface OpenApiDocumentResponse {
  [key: string]: unknown;
}

/**
 * The provider operation.
 */
export type Operation = (typeof Operation)[keyof typeof Operation];

export const Operation = {
  update: "update",
  create: "create",
} as const;

/**
 * One page of tracked items in a library.
 */
export interface Page {
  entries: Entry[];
  nextCursor?: string | null;
}

export interface PolicyRequest {
  destination: string;
  displayName: string;
  intervalMinutes?: number | null;
  requiresReview: boolean;
  source: string;
}

export interface PolicyResponse {
  destination: LibraryResponse;
  displayName: string;
  id: string;
  intervalMinutes?: number | null;
  nextRunAt?: string | null;
  requiresReview: boolean;
  source: LibraryResponse;
}

/**
 * The operations the provider supports for a library. Check the item's capability profile for field-level permissions.
 */
export interface Profile {
  capabilityProfiles: CapabilityProfile[];
  identityNamespaces?: string[];
  lookupNamespaces: string[];
  maximumWrites: number;
  mutation?: null | MutationContract;
}

/**
 * The changes planned for one destination item. A proposal is not proof that the provider applied it.
 */
export interface ProposedWrite {
  before: FieldValue[];
  contributors: Contributor[];
  destination: string;
  fields: FieldValue[];
  interpretation: string;
  itemKey: string;
  operation: Operation;
  title: string;
}

/**
 * A provider found in the provider folder.
 */
export interface ProviderResponse {
  providerId: string;
}

/**
 * Replaces the non-secret settings and patches named secrets.
 */
export interface ReconfigureConnectionRequest {
  secretPatches: AdapterSecretPatchRequest[];
  settings: AdapterSettingRequest[];
}

/**
 * The new display name.
 */
export interface RenameConnectionRequest {
  displayName: string;
}

/**
 * `approve` queues changes. `skip` rejects proposals.
 */
export type ReviewDecision =
  | {
      action: "approve";
    }
  | {
      action: "skip";
    };

/**
 * A single decision applied to the selected writes in one run.
 */
export interface Review {
  decision: ReviewDecision;
  reviewToken: string;
  writes?: string[] | null;
}

/**
 * `awaiting_review` indicates a saved plan. While `applying`, individual writes may still need review.
 */
export type RunStatus = (typeof RunStatus)[keyof typeof RunStatus];

export const RunStatus = {
  queued: "queued",
  planning: "planning",
  awaiting_review: "awaiting_review",
  applying: "applying",
  completed: "completed",
  failed: "failed",
  cancelled: "cancelled",
} as const;

/**
 * Why Trakkin queued the run.
 */
export type RunTrigger = (typeof RunTrigger)[keyof typeof RunTrigger];

export const RunTrigger = {
  manual: "manual",
  schedule: "schedule",
} as const;

/**
 * One execution of a policy.
 */
export interface Run {
  createdAt: number;
  error?: string | null;
  id: string;
  name: string;
  policyId?: string | null;
  reviewToken: string;
  status: RunStatus;
  trigger: RunTrigger;
  writeCount: number;
}

/**
 * A `queued` write may wait for the provider. A `blocked` write no longer fits the destination.
 */
export type WriteStatus = (typeof WriteStatus)[keyof typeof WriteStatus];

export const WriteStatus = {
  review: "review",
  queued: "queued",
  dispatching: "dispatching",
  applied: "applied",
  failed: "failed",
  skipped: "skipped",
  blocked: "blocked",
  cancelled: "cancelled",
} as const;

/**
 * Delivery status for one proposed write.
 */
export interface WriteDetail {
  attempts: number;
  document: ProposedWrite;
  error?: string | null;
  id: string;
  outcome?: string | null;
  status: WriteStatus;
}

/**
 * A run with the first page of writes.
 */
export interface RunDetail {
  nextWriteCursor?: string | null;
  run: Run;
  writes: WriteDetail[];
}

/**
 * Runs matching the filters, newest first.
 */
export interface RunsPage {
  nextCursor?: string | null;
  runs: Run[];
}

/**
 * `partial` means the scan could not confirm the whole library. Do not treat missing items as deletions.
 */
export type ScanStatus = (typeof ScanStatus)[keyof typeof ScanStatus];

export const ScanStatus = {
  queued: "queued",
  running: "running",
  complete: "complete",
  partial: "partial",
  failed: "failed",
} as const;

/**
 * One pass over a library.
 */
export interface Scan {
  confirmationsPending?: boolean | null;
  error?: string | null;
  id: string;
  itemCount: number;
  lastCompleteAt?: number | null;
  sourceId: string;
  status: ScanStatus;
}

export interface Unmatched {
  count: number;
  key: string;
  title: string;
}

/**
 * One page of a run's writes. Keep the same run ID when following `nextCursor`.
 */
export interface WritesPage {
  nextCursor?: string | null;
  writes: WriteDetail[];
}

export type GetCatalogParams = {
  parent?: string;
  search?: string;
  limit?: number;
  cursor?: string;
};

export type RunsParams = {
  policyId?: string;
  status?: RunStatus;
  cursor?: string;
};

export type RunWritesParams = {
  cursor?: string;
};

export const getListConnectionsUrl = () => {
  return `/api/v1/connections`;
};

/**
 * Reads the last discovery results. To check for new libraries, start source discovery on the connection.
 * @summary List connections and their libraries
 */
export const listConnections = async (
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionDirectoryResponse[]> => {
  return generatedFetch<ConnectionDirectoryResponse[]>(getListConnectionsUrl(), {
    ...options,
    method: "GET",
  });
};

export const getCreateConnectionUrl = () => {
  return `/api/v1/connections`;
};

/**
 * Use the ID of an installed provider. Creating the connection stores its configuration. To find out which settings it accepts, inspect the new connection.
 * @summary Create a connection
 */
export const createConnection = async (
  createConnectionRequest: CreateConnectionRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<ConnectionResponse>(getCreateConnectionUrl(), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(createConnectionRequest),
  });
};

export const getDeleteConnectionUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}`;
};

/**
 * Deletes the connection with its credentials, its libraries and the policies that use them. The provider account keeps its data.
 * @summary Remove a connection
 */
export const deleteConnection = async (
  connectionId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<void> => {
  return generatedFetch<void>(getDeleteConnectionUrl(connectionId), {
    ...options,
    method: "DELETE",
  });
};

export const getRenameConnectionUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}`;
};

/**
 * Changes the display name in Trakkin. The provider account and its libraries keep their names.
 * @summary Rename a connection
 */
export const renameConnection = async (
  connectionId: string,
  renameConnectionRequest: RenameConnectionRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<ConnectionResponse>(getRenameConnectionUrl(connectionId), {
    ...options,
    method: "PATCH",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(renameConnectionRequest),
  });
};

export const getReconfigureConnectionUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/configuration`;
};

/**
 * Send the complete settings list and only the secrets you want to change. A secret patch with no value removes that secret.
 * @summary Replace connection settings
 */
export const reconfigureConnection = async (
  connectionId: string,
  reconfigureConnectionRequest: ReconfigureConnectionRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<ConnectionResponse>(getReconfigureConnectionUrl(connectionId), {
    ...options,
    method: "PUT",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(reconfigureConnectionRequest),
  });
};

export const getGetSourceDiscoveryUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/discovery`;
};

/**
 * Poll until `terminal` is true, then fetch the connection's sources to see the results.
 * @summary Check source discovery
 */
export const getSourceDiscovery = async (
  connectionId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<null | ConnectionDiscovery> => {
  return generatedFetch<null | ConnectionDiscovery>(getGetSourceDiscoveryUrl(connectionId), {
    ...options,
    method: "GET",
  });
};

export const getStartSourceDiscoveryUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/discovery`;
};

/**
 * Queues a check for accounts and libraries. If a check is already in progress, Trakkin returns that job instead of starting another.
 * @summary Discover libraries on a connection
 */
export const startSourceDiscovery = async (
  connectionId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionDiscovery> => {
  return generatedFetch<ConnectionDiscovery>(getStartSourceDiscoveryUrl(connectionId), {
    ...options,
    method: "POST",
  });
};

export const getInspectConnectionUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/inspection`;
};

/**
 * Asks the provider which fields it accepts and checks the saved settings. Configured secrets appear by key only.
 * @summary Inspect connection settings
 */
export const inspectConnection = async (
  connectionId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionInspectionResponse> => {
  return generatedFetch<ConnectionInspectionResponse>(getInspectConnectionUrl(connectionId), {
    ...options,
    method: "GET",
  });
};

export const getListConnectionSourcesUrl = (connectionId: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(connectionId))}/sources`;
};

/**
 * Use the source IDs from this list to select libraries for scanning or synchronization. This request does not run discovery.
 * @summary List discovered libraries
 */
export const listConnectionSources = async (
  connectionId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionSourceResponse[]> => {
  return generatedFetch<ConnectionSourceResponse[]>(getListConnectionSourcesUrl(connectionId), {
    ...options,
    method: "GET",
  });
};

export const getListMappingSourcesUrl = () => {
  return `/api/v1/mappings/sources`;
};

/**
 * Older sources take precedence over newer ones. The file `mappings.trk` in the data directory comes before all of them. A source keeps the mappings of its last valid revision when a check fails.
 * @summary List mapping sources
 */
export const listMappingSources = async (
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingSourceResponse[]> => {
  return generatedFetch<MappingSourceResponse[]>(getListMappingSourcesUrl(), {
    ...options,
    method: "GET",
  });
};

export const getAddMappingSourceUrl = () => {
  return `/api/v1/mappings/sources`;
};

/**
 * Trakkin checks the branch at once and then every hour.
 * @summary Add a Git mapping source
 */
export const addMappingSource = async (
  addMappingSourceRequest: AddMappingSourceRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingSourceResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<MappingSourceResponse>(getAddMappingSourceUrl(), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(addMappingSourceRequest),
  });
};

export const getRemoveMappingSourceUrl = (sourceId: string) => {
  return `/api/v1/mappings/sources/${encodeURIComponent(String(sourceId))}`;
};

/**
 * Drops the imported records for this source. The remote repository is untouched.
 * @summary Remove a Git mapping source
 */
export const removeMappingSource = async (
  sourceId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<void> => {
  return generatedFetch<void>(getRemoveMappingSourceUrl(sourceId), {
    ...options,
    method: "DELETE",
  });
};

export const getCheckMappingSourceUrl = (sourceId: string) => {
  return `/api/v1/mappings/sources/${encodeURIComponent(String(sourceId))}/check`;
};

/**
 * @summary Look for new mappings
 */
export const checkMappingSource = async (
  sourceId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<void> => {
  return generatedFetch<void>(getCheckMappingSourceUrl(sourceId), {
    ...options,
    method: "POST",
  });
};

export const getGetOpenapiUrl = () => {
  return `/api/v1/openapi.json`;
};

/**
 * Use this endpoint to check the request and response formats supported by the running server.
 * @summary Download the OpenAPI document
 */
export const getOpenapi = async (options?: Parameters<typeof generatedFetch>[1]): Promise<OpenApiDocumentResponse> => {
  return generatedFetch<OpenApiDocumentResponse>(getGetOpenapiUrl(), {
    ...options,
    method: "GET",
  });
};

export const getListProvidersUrl = () => {
  return `/api/v1/providers`;
};

/**
 * Shows the executables in the provider folder.
 * @summary List installed providers
 */
export const listProviders = async (options?: Parameters<typeof generatedFetch>[1]): Promise<ProviderResponse[]> => {
  return generatedFetch<ProviderResponse[]>(getListProvidersUrl(), {
    ...options,
    method: "GET",
  });
};

export const getGetCatalogUrl = (sourceId: string, params?: GetCatalogParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0
    ? `/api/v1/sources/${encodeURIComponent(String(sourceId))}/items?${stringifiedParams}`
    : `/api/v1/sources/${encodeURIComponent(String(sourceId))}/items`;
};

/**
 * Reads tracked items from the local catalog. By default you get top-level items. Use `parent` to open a branch or `search` to find titles at any level.
 * @summary Browse a library
 */
export const getCatalog = async (
  sourceId: string,
  params?: GetCatalogParams,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<Page> => {
  return generatedFetch<Page>(getGetCatalogUrl(sourceId, params), {
    ...options,
    method: "GET",
  });
};

export const getGetItemUrl = (sourceId: string, key: string) => {
  return `/api/v1/sources/${encodeURIComponent(String(sourceId))}/items/${encodeURIComponent(String(key))}`;
};

/**
 * Reads the last stored observation without contacting the provider.
 * @summary Get a catalog item
 */
export const getItem = async (
  sourceId: string,
  key: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<Item> => {
  return generatedFetch<Item>(getGetItemUrl(sourceId, key), {
    ...options,
    method: "GET",
  });
};

export const getProfileUrl = (sourceId: string) => {
  return `/api/v1/sources/${encodeURIComponent(String(sourceId))}/profile`;
};

/**
 * Asks the provider for its current capabilities and records the result. Match an item's `capabilityProfile` to an entry in `capabilityProfiles` before editing it.
 * @summary Get current library capabilities
 */
export const profile = async (sourceId: string, options?: Parameters<typeof generatedFetch>[1]): Promise<Profile> => {
  return generatedFetch<Profile>(getProfileUrl(sourceId), {
    ...options,
    method: "GET",
  });
};

export const getStartScanUrl = (sourceId: string) => {
  return `/api/v1/sources/${encodeURIComponent(String(sourceId))}/scans`;
};

/**
 * If a scan is already queued or running, Trakkin returns it instead of starting a second one. Poll the latest scan for progress.
 * @summary Queue a library scan
 */
export const startScan = async (sourceId: string, options?: Parameters<typeof generatedFetch>[1]): Promise<Scan> => {
  return generatedFetch<Scan>(getStartScanUrl(sourceId), {
    ...options,
    method: "POST",
  });
};

export const getLatestScanUrl = (sourceId: string) => {
  return `/api/v1/sources/${encodeURIComponent(String(sourceId))}/scans/latest`;
};

/**
 * A partial scan may leave items unconfirmed.
 * @summary Check the latest library scan
 */
export const latestScan = async (
  sourceId: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<null | Scan> => {
  return generatedFetch<null | Scan>(getLatestScanUrl(sourceId), {
    ...options,
    method: "GET",
  });
};

export const getListPoliciesUrl = () => {
  return `/api/v1/sync/policies`;
};

/**
 * @summary List policies
 */
export const listPolicies = async (options?: Parameters<typeof generatedFetch>[1]): Promise<PolicyResponse[]> => {
  return generatedFetch<PolicyResponse[]>(getListPoliciesUrl(), {
    ...options,
    method: "GET",
  });
};

export const getCreatePolicyUrl = () => {
  return `/api/v1/sync/policies`;
};

/**
 * @summary Create a policy
 */
export const createPolicy = async (
  policyRequest: PolicyRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<PolicyResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<PolicyResponse>(getCreatePolicyUrl(), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(policyRequest),
  });
};

export const getUpdatePolicyUrl = (id: string) => {
  return `/api/v1/sync/policies/${encodeURIComponent(String(id))}`;
};

/**
 * @summary Change a policy
 */
export const updatePolicy = async (
  id: string,
  policyRequest: PolicyRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<PolicyResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<PolicyResponse>(getUpdatePolicyUrl(id), {
    ...options,
    method: "PUT",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(policyRequest),
  });
};

export const getDeletePolicyUrl = (id: string) => {
  return `/api/v1/sync/policies/${encodeURIComponent(String(id))}`;
};

/**
 * @summary Delete a policy
 */
export const deletePolicy = async (id: string, options?: Parameters<typeof generatedFetch>[1]): Promise<void> => {
  return generatedFetch<void>(getDeletePolicyUrl(id), {
    ...options,
    method: "DELETE",
  });
};

export const getStartUrl = (id: string) => {
  return `/api/v1/sync/policies/${encodeURIComponent(String(id))}/runs`;
};

/**
 * Queues planning, which may look up missing items through providers.
 * @summary Start a policy run
 */
export const start = async (id: string, options?: Parameters<typeof generatedFetch>[1]): Promise<RunDetail> => {
  return generatedFetch<RunDetail>(getStartUrl(id), {
    ...options,
    method: "POST",
  });
};

export const getRunsUrl = (params?: RunsParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0 ? `/api/v1/sync/runs?${stringifiedParams}` : `/api/v1/sync/runs`;
};

/**
 * Runs appear newest first. Keep the same filters when following a cursor.
 * @summary List synchronization runs
 */
export const runs = async (params?: RunsParams, options?: Parameters<typeof generatedFetch>[1]): Promise<RunsPage> => {
  return generatedFetch<RunsPage>(getRunsUrl(params), {
    ...options,
    method: "GET",
  });
};

export const getRunUrl = (id: string) => {
  return `/api/v1/sync/runs/${encodeURIComponent(String(id))}`;
};

/**
 * Review counts cover the whole run. Only the first page of writes is included. Pass `nextWriteCursor` to the writes endpoint for the rest.
 * @summary Get a synchronization run
 */
export const run = async (id: string, options?: Parameters<typeof generatedFetch>[1]): Promise<RunDetail> => {
  return generatedFetch<RunDetail>(getRunUrl(id), {
    ...options,
    method: "GET",
  });
};

export const getCancelUrl = (id: string) => {
  return `/api/v1/sync/runs/${encodeURIComponent(String(id))}/cancel`;
};

/**
 * Stops planning and cancels unsent writes. A request already sent to a provider may still take effect.
 * @summary Cancel a run
 */
export const cancel = async (id: string, options?: Parameters<typeof generatedFetch>[1]): Promise<void> => {
  return generatedFetch<void>(getCancelUrl(id), {
    ...options,
    method: "POST",
  });
};

export const getReviewUrl = (id: string) => {
  return `/api/v1/sync/runs/${encodeURIComponent(String(id))}/review`;
};

/**
 * Review up to 1,000 writes together.
 * @summary Review selected writes
 */
export const review = async (
  id: string,
  reviewBody: Review,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<RunDetail> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Symbol.iterator in h) {
      return Object.fromEntries(
        Array.from(h as Iterable<Iterable<string>>, (entry) => Array.from(entry) as [string, string]),
      );
    }
    const headers: Record<string, string | readonly string[]> = {};
    for (const [name, value] of Object.entries<string | readonly string[] | undefined>(h)) {
      if (value !== undefined) headers[name] = value;
    }
    return headers;
  };
  return generatedFetch<RunDetail>(getReviewUrl(id), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(reviewBody),
  });
};

export const getListUnmatchedUrl = (id: string) => {
  return `/api/v1/sync/runs/${encodeURIComponent(String(id))}/unmatched`;
};

/**
 * @summary List what a run could not match
 */
export const listUnmatched = async (
  id: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<Unmatched[]> => {
  return generatedFetch<Unmatched[]>(getListUnmatchedUrl(id), {
    ...options,
    method: "GET",
  });
};

export const getRunWritesUrl = (id: string, params?: RunWritesParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0
    ? `/api/v1/sync/runs/${encodeURIComponent(String(id))}/writes?${stringifiedParams}`
    : `/api/v1/sync/runs/${encodeURIComponent(String(id))}/writes`;
};

/**
 * Start with `nextWriteCursor` from the run detail, then use `nextCursor` from each page.
 * @summary Page through a run's writes
 */
export const runWrites = async (
  id: string,
  params?: RunWritesParams,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<WritesPage> => {
  return generatedFetch<WritesPage>(getRunWritesUrl(id, params), {
    ...options,
    method: "GET",
  });
};

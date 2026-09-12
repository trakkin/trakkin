import { generatedFetch } from "../client.ts";
export interface AddMappingSourceRequest {
  branch: string;
  displayName: string;
  repository: string;
}

export interface ConfigurationFieldResponse {
  displayName: string;
  key: string;
  placeholder: string;
  required: boolean;
  secret: boolean;
}

export type ConnectionConfigurationResponseSettings = { [key: string]: string };

export interface ConnectionConfigurationResponse {
  fields: ConfigurationFieldResponse[];
  settings: ConnectionConfigurationResponseSettings;
}

export interface ConnectionResponse {
  createdAt: string;
  displayName: string;
  id: string;
  providerId: string;
}

export interface Contributor {
  key: string;
  title: string;
}

export type CreateConnectionRequestSettings = { [key: string]: string };

export interface CreateConnectionRequest {
  displayName: string;
  providerId: string;
  settings: CreateConnectionRequestSettings;
}

export interface Extent {
  axis: string;
  count: number;
}

export type Field =
  | {
      kind: "completed";
    }
  | {
      axis: string;
      kind: "progress";
    };

export type ItemValue =
  | {
      kind: "flag";
      value: boolean;
    }
  | {
      kind: "count";
      value: number;
    };

export interface FieldValue {
  field: Field;
  value: ItemValue;
}

export interface ItemResponse {
  addresses: string[];
  extents: Extent[];
  fields: FieldValue[];
  key: string;
  title: string;
}

export type EntryResponse = ItemResponse & {
  children: number;
};

/**
 * A validation problem with one request field.
 */
export interface FieldProblemResponse {
  code: string;
  message: string;
  path: string;
}

/**
 * Canonical base-10 integer string from -9223372036854775808 to 9223372036854775807.
 * @pattern ^(0|-?[1-9][0-9]{0,18})$
 */
export type Signed64 = string;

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

export type ItemDetailResponse = EntryResponse & {
  ancestors: ItemResponse[];
};

export interface LibraryResponse {
  id: string;
  name: string;
}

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
 * An OpenAPI document with paths and component schemas for this build.
 */
export interface OpenApiDocumentResponse {
  [key: string]: unknown;
}

export interface PageResponse {
  items: EntryResponse[];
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

export interface ProviderResponse {
  id: string;
}

export type ReconfigureConnectionRequestSettings = { [key: string]: string };

export interface ReconfigureConnectionRequest {
  settings: ReconfigureConnectionRequestSettings;
}

export interface RenameConnectionRequest {
  displayName: string;
}

export interface ReviewRequest {
  include: boolean;
}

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

export interface RunResponse {
  applied: number;
  changes: number;
  createdAt: string;
  destination: LibraryResponse;
  error?: string | null;
  failed: number;
  finishedAt?: string | null;
  id: string;
  policyId: string;
  policyName: string;
  source: LibraryResponse;
  status: RunStatus;
}

export type ScanStatus = (typeof ScanStatus)[keyof typeof ScanStatus];

export const ScanStatus = {
  queued: "queued",
  running: "running",
  complete: "complete",
  failed: "failed",
} as const;

export interface ScanResponse {
  error?: string | null;
  finishedAt?: string | null;
  id: string;
  itemCount: number;
  status: ScanStatus;
}

export interface SourceResponse {
  connectionId: string;
  displayName: string;
  id: string;
}

export interface Unmatched {
  count: number;
  key: string;
  title: string;
}

export type WriteStatus = (typeof WriteStatus)[keyof typeof WriteStatus];

export const WriteStatus = {
  review: "review",
  queued: "queued",
  writing: "writing",
  applied: "applied",
  unchanged: "unchanged",
  skipped: "skipped",
  failed: "failed",
  cancelled: "cancelled",
} as const;

export interface WriteResponse {
  ancestors: string[];
  attempts: number;
  contributors: Contributor[];
  destination: ItemResponse;
  error?: string | null;
  fields: FieldValue[];
  id: string;
  nextAttemptAt: string;
  status: WriteStatus;
}

export type ListItemsParams = {
  parent?: string;
  search?: string;
  limit?: number;
  cursor?: string;
};

export const getListConnectionsUrl = () => {
  return `/api/v1/connections`;
};

/**
 * @summary List connections
 */
export const listConnections = async (
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionResponse[]> => {
  return generatedFetch<ConnectionResponse[]>(getListConnectionsUrl(), {
    ...options,
    method: "GET",
  });
};

export const getCreateConnectionUrl = () => {
  return `/api/v1/connections`;
};

/**
 * @summary Add a connection
 */
export const createConnection = async (
  createConnectionRequest: CreateConnectionRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Array.isArray(h)) return Object.fromEntries(h);
    return h;
  };
  return generatedFetch<ConnectionResponse>(getCreateConnectionUrl(), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(createConnectionRequest),
  });
};

export const getDeleteConnectionUrl = (id: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(id))}`;
};

/**
 * @summary Remove a connection
 */
export const deleteConnection = async (id: string, options?: Parameters<typeof generatedFetch>[1]): Promise<void> => {
  return generatedFetch<void>(getDeleteConnectionUrl(id), {
    ...options,
    method: "DELETE",
  });
};

export const getRenameConnectionUrl = (id: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(id))}`;
};

/**
 * @summary Rename a connection
 */
export const renameConnection = async (
  id: string,
  renameConnectionRequest: RenameConnectionRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Array.isArray(h)) return Object.fromEntries(h);
    return h;
  };
  return generatedFetch<ConnectionResponse>(getRenameConnectionUrl(id), {
    ...options,
    method: "PATCH",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(renameConnectionRequest),
  });
};

export const getGetConfigurationUrl = (id: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(id))}/configuration`;
};

/**
 * @summary Read the settings of a connection
 */
export const getConfiguration = async (
  id: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConnectionConfigurationResponse> => {
  return generatedFetch<ConnectionConfigurationResponse>(getGetConfigurationUrl(id), {
    ...options,
    method: "GET",
  });
};

export const getReconfigureConnectionUrl = (id: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(id))}/configuration`;
};

/**
 * @summary Change the settings of a connection
 */
export const reconfigureConnection = async (
  id: string,
  reconfigureConnectionRequest: ReconfigureConnectionRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<void> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Array.isArray(h)) return Object.fromEntries(h);
    return h;
  };
  return generatedFetch<void>(getReconfigureConnectionUrl(id), {
    ...options,
    method: "PUT",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(reconfigureConnectionRequest),
  });
};

export const getDiscoverSourcesUrl = (id: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(id))}/discovery`;
};

/**
 * @summary Look for new libraries
 */
export const discoverSources = async (
  id: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<SourceResponse[]> => {
  return generatedFetch<SourceResponse[]>(getDiscoverSourcesUrl(id), {
    ...options,
    method: "POST",
  });
};

export const getListSourcesUrl = (id: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(id))}/sources`;
};

/**
 * @summary List the libraries of a connection
 */
export const listSources = async (
  id: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<SourceResponse[]> => {
  return generatedFetch<SourceResponse[]>(getListSourcesUrl(id), {
    ...options,
    method: "GET",
  });
};

export const getListMappingSourcesUrl = () => {
  return `/api/v1/mappings/sources`;
};

/**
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
 * @summary Add a mapping source
 */
export const addMappingSource = async (
  addMappingSourceRequest: AddMappingSourceRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<MappingSourceResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Array.isArray(h)) return Object.fromEntries(h);
    return h;
  };
  return generatedFetch<MappingSourceResponse>(getAddMappingSourceUrl(), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(addMappingSourceRequest),
  });
};

export const getRemoveMappingSourceUrl = (id: string) => {
  return `/api/v1/mappings/sources/${encodeURIComponent(String(id))}`;
};

/**
 * @summary Remove a mapping source
 */
export const removeMappingSource = async (
  id: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<void> => {
  return generatedFetch<void>(getRemoveMappingSourceUrl(id), {
    ...options,
    method: "DELETE",
  });
};

export const getCheckMappingSourceUrl = (id: string) => {
  return `/api/v1/mappings/sources/${encodeURIComponent(String(id))}/check`;
};

/**
 * @summary Look for new mappings
 */
export const checkMappingSource = async (id: string, options?: Parameters<typeof generatedFetch>[1]): Promise<void> => {
  return generatedFetch<void>(getCheckMappingSourceUrl(id), {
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
 * @summary List installed providers
 */
export const listProviders = async (options?: Parameters<typeof generatedFetch>[1]): Promise<ProviderResponse[]> => {
  return generatedFetch<ProviderResponse[]>(getListProvidersUrl(), {
    ...options,
    method: "GET",
  });
};

export const getDescribeProviderUrl = (id: string) => {
  return `/api/v1/providers/${encodeURIComponent(String(id))}/settings`;
};

/**
 * @summary Describe the settings a provider needs
 */
export const describeProvider = async (
  id: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ConfigurationFieldResponse[]> => {
  return generatedFetch<ConfigurationFieldResponse[]>(getDescribeProviderUrl(id), {
    ...options,
    method: "GET",
  });
};

export const getGetSourceUrl = (id: string) => {
  return `/api/v1/sources/${encodeURIComponent(String(id))}`;
};

/**
 * @summary Read a library
 */
export const getSource = async (
  id: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<SourceResponse> => {
  return generatedFetch<SourceResponse>(getGetSourceUrl(id), {
    ...options,
    method: "GET",
  });
};

export const getListItemsUrl = (id: string, params?: ListItemsParams) => {
  const normalizedParams = new URLSearchParams();

  Object.entries(params || {}).forEach(([key, value]) => {
    if (value !== undefined) {
      normalizedParams.append(key, value === null ? "null" : String(value));
    }
  });

  const stringifiedParams = normalizedParams.toString();

  return stringifiedParams.length > 0
    ? `/api/v1/sources/${encodeURIComponent(String(id))}/items?${stringifiedParams}`
    : `/api/v1/sources/${encodeURIComponent(String(id))}/items`;
};

/**
 * @summary Browse a library
 */
export const listItems = async (
  id: string,
  params?: ListItemsParams,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<PageResponse> => {
  return generatedFetch<PageResponse>(getListItemsUrl(id, params), {
    ...options,
    method: "GET",
  });
};

export const getGetItemUrl = (id: string, key: string) => {
  return `/api/v1/sources/${encodeURIComponent(String(id))}/items/${encodeURIComponent(String(key))}`;
};

/**
 * @summary Read an item
 */
export const getItem = async (
  id: string,
  key: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<ItemDetailResponse> => {
  return generatedFetch<ItemDetailResponse>(getGetItemUrl(id, key), {
    ...options,
    method: "GET",
  });
};

export const getStartScanUrl = (id: string) => {
  return `/api/v1/sources/${encodeURIComponent(String(id))}/scans`;
};

/**
 * @summary Read a library again
 */
export const startScan = async (id: string, options?: Parameters<typeof generatedFetch>[1]): Promise<ScanResponse> => {
  return generatedFetch<ScanResponse>(getStartScanUrl(id), {
    ...options,
    method: "POST",
  });
};

export const getLatestScanUrl = (id: string) => {
  return `/api/v1/sources/${encodeURIComponent(String(id))}/scans/latest`;
};

/**
 * @summary Read the latest scan of a library
 */
export const latestScan = async (
  id: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<null | ScanResponse> => {
  return generatedFetch<null | ScanResponse>(getLatestScanUrl(id), {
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
    if (Array.isArray(h)) return Object.fromEntries(h);
    return h;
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
    if (Array.isArray(h)) return Object.fromEntries(h);
    return h;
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

export const getStartRunUrl = (id: string) => {
  return `/api/v1/sync/policies/${encodeURIComponent(String(id))}/runs`;
};

/**
 * @summary Run a policy
 */
export const startRun = async (id: string, options?: Parameters<typeof generatedFetch>[1]): Promise<RunResponse> => {
  return generatedFetch<RunResponse>(getStartRunUrl(id), {
    ...options,
    method: "POST",
  });
};

export const getListRunsUrl = () => {
  return `/api/v1/sync/runs`;
};

/**
 * @summary List recent runs
 */
export const listRuns = async (options?: Parameters<typeof generatedFetch>[1]): Promise<RunResponse[]> => {
  return generatedFetch<RunResponse[]>(getListRunsUrl(), {
    ...options,
    method: "GET",
  });
};

export const getGetRunUrl = (id: string) => {
  return `/api/v1/sync/runs/${encodeURIComponent(String(id))}`;
};

/**
 * @summary Read a run
 */
export const getRun = async (id: string, options?: Parameters<typeof generatedFetch>[1]): Promise<RunResponse> => {
  return generatedFetch<RunResponse>(getGetRunUrl(id), {
    ...options,
    method: "GET",
  });
};

export const getApplyRunUrl = (id: string) => {
  return `/api/v1/sync/runs/${encodeURIComponent(String(id))}/apply`;
};

/**
 * @summary Write the changes of a reviewed run
 */
export const applyRun = async (id: string, options?: Parameters<typeof generatedFetch>[1]): Promise<RunResponse> => {
  return generatedFetch<RunResponse>(getApplyRunUrl(id), {
    ...options,
    method: "POST",
  });
};

export const getCancelRunUrl = (id: string) => {
  return `/api/v1/sync/runs/${encodeURIComponent(String(id))}/cancel`;
};

/**
 * @summary Cancel a run
 */
export const cancelRun = async (id: string, options?: Parameters<typeof generatedFetch>[1]): Promise<RunResponse> => {
  return generatedFetch<RunResponse>(getCancelRunUrl(id), {
    ...options,
    method: "POST",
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

export const getListWritesUrl = (id: string) => {
  return `/api/v1/sync/runs/${encodeURIComponent(String(id))}/writes`;
};

/**
 * @summary List the writes of a run
 */
export const listWrites = async (
  id: string,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<WriteResponse[]> => {
  return generatedFetch<WriteResponse[]>(getListWritesUrl(id), {
    ...options,
    method: "GET",
  });
};

export const getReviewWriteUrl = (id: string, writeId: string) => {
  return `/api/v1/sync/runs/${encodeURIComponent(String(id))}/writes/${encodeURIComponent(String(writeId))}`;
};

/**
 * @summary Keep or leave out a change
 */
export const reviewWrite = async (
  id: string,
  writeId: string,
  reviewRequest: ReviewRequest,
  options?: Parameters<typeof generatedFetch>[1],
): Promise<WriteResponse> => {
  const getHeaders = (h?: NonNullable<RequestInit["headers"]>): Record<string, string | readonly string[]> => {
    if (!h) return {};
    if (h instanceof Headers) return Object.fromEntries(h.entries());
    if (Array.isArray(h)) return Object.fromEntries(h);
    return h;
  };
  return generatedFetch<WriteResponse>(getReviewWriteUrl(id, writeId), {
    ...options,
    method: "PATCH",
    headers: { "Content-Type": "application/json", ...getHeaders(options?.headers) },
    body: JSON.stringify(reviewRequest),
  });
};

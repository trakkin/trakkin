import { generatedFetch } from "../client.ts";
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

export interface ChangeResponse {
  contributors: ItemResponse[];
  destination: ItemResponse;
  fields: FieldValue[];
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

export type CreateConnectionRequestSettings = { [key: string]: string };

export interface CreateConnectionRequest {
  displayName: string;
  providerId: string;
  settings: CreateConnectionRequestSettings;
}

export type EntryResponse = ItemResponse & {
  children: number;
};

export interface FieldProblemResponse {
  code: string;
  message: string;
  path: string;
}

export interface ErrorResponse {
  code: string;
  fieldProblems: FieldProblemResponse[];
  message: string;
}

export type ItemDetailResponse = EntryResponse & {
  ancestors: ItemResponse[];
};

export interface PageResponse {
  items: EntryResponse[];
  nextCursor?: string | null;
}

export interface UnmatchedResponse {
  count: number;
  item: ItemResponse;
}

export interface PlanResponse {
  changes: ChangeResponse[];
  unmatched: UnmatchedResponse[];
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

export interface Route {
  destination: string;
  source: string;
}

export type WriteResponse = ChangeResponse & {
  error?: null | ErrorResponse;
};

export interface RunResponse {
  unmatched: UnmatchedResponse[];
  writes: WriteResponse[];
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
export const listConnections = async (options?: RequestInit): Promise<ConnectionResponse[]> => {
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
  options?: RequestInit,
): Promise<ConnectionResponse> => {
  return generatedFetch<ConnectionResponse>(getCreateConnectionUrl(), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...options?.headers },
    body: JSON.stringify(createConnectionRequest),
  });
};

export const getDeleteConnectionUrl = (id: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(id))}`;
};

/**
 * @summary Remove a connection
 */
export const deleteConnection = async (id: string, options?: RequestInit): Promise<void> => {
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
  options?: RequestInit,
): Promise<ConnectionResponse> => {
  return generatedFetch<ConnectionResponse>(getRenameConnectionUrl(id), {
    ...options,
    method: "PATCH",
    headers: { "Content-Type": "application/json", ...options?.headers },
    body: JSON.stringify(renameConnectionRequest),
  });
};

export const getGetConfigurationUrl = (id: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(id))}/configuration`;
};

/**
 * @summary Read the settings of a connection
 */
export const getConfiguration = async (id: string, options?: RequestInit): Promise<ConnectionConfigurationResponse> => {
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
  options?: RequestInit,
): Promise<void> => {
  return generatedFetch<void>(getReconfigureConnectionUrl(id), {
    ...options,
    method: "PUT",
    headers: { "Content-Type": "application/json", ...options?.headers },
    body: JSON.stringify(reconfigureConnectionRequest),
  });
};

export const getDiscoverSourcesUrl = (id: string) => {
  return `/api/v1/connections/${encodeURIComponent(String(id))}/discovery`;
};

/**
 * @summary Look for new libraries
 */
export const discoverSources = async (id: string, options?: RequestInit): Promise<SourceResponse[]> => {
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
export const listSources = async (id: string, options?: RequestInit): Promise<SourceResponse[]> => {
  return generatedFetch<SourceResponse[]>(getListSourcesUrl(id), {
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
export const listProviders = async (options?: RequestInit): Promise<ProviderResponse[]> => {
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
export const describeProvider = async (id: string, options?: RequestInit): Promise<ConfigurationFieldResponse[]> => {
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
export const getSource = async (id: string, options?: RequestInit): Promise<SourceResponse> => {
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
export const listItems = async (id: string, params?: ListItemsParams, options?: RequestInit): Promise<PageResponse> => {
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
export const getItem = async (id: string, key: string, options?: RequestInit): Promise<ItemDetailResponse> => {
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
export const startScan = async (id: string, options?: RequestInit): Promise<ScanResponse> => {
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
export const latestScan = async (id: string, options?: RequestInit): Promise<null | ScanResponse> => {
  return generatedFetch<null | ScanResponse>(getLatestScanUrl(id), {
    ...options,
    method: "GET",
  });
};

export const getPreviewSyncUrl = () => {
  return `/api/v1/sync/preview`;
};

/**
 * @summary Compare two libraries
 */
export const previewSync = async (route: Route, options?: RequestInit): Promise<PlanResponse> => {
  return generatedFetch<PlanResponse>(getPreviewSyncUrl(), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...options?.headers },
    body: JSON.stringify(route),
  });
};

export const getRunSyncUrl = () => {
  return `/api/v1/sync/runs`;
};

/**
 * @summary Apply the changes between two libraries
 */
export const runSync = async (route: Route, options?: RequestInit): Promise<RunResponse> => {
  return generatedFetch<RunResponse>(getRunSyncUrl(), {
    ...options,
    method: "POST",
    headers: { "Content-Type": "application/json", ...options?.headers },
    body: JSON.stringify(route),
  });
};

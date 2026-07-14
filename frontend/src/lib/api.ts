export type Provider = {
  id: string;
};

export type ConfigurationField = {
  key: string;
  displayName: string;
  required: boolean;
  secret: boolean;
  placeholder: string;
};

export type NewConnection = {
  providerId: string;
  displayName: string;
  settings: Record<string, string>;
};

export type Configuration = {
  fields: ConfigurationField[];
  settings: Record<string, string>;
};

export type Connection = {
  id: string;
  providerId: string;
  displayName: string;
  createdAt: string;
};

export type Source = {
  id: string;
  connectionId: string;
  displayName: string;
};

export type Item = {
  key: string;
  title: string;
  references: string[];
  completed: boolean;
};

export type ItemPage = {
  items: Item[];
  nextCursor: string | null;
};

export type Browse = {
  search?: string;
  cursor?: string;
};

export type Scan = {
  id: string;
  status: "queued" | "running" | "complete" | "failed";
  itemCount: number;
  finishedAt: string | null;
  error: string | null;
};

export type Route = {
  source: string;
  destination: string;
};

export type Change = {
  item: Item;
  destination: Item;
};

export type Plan = {
  changes: Change[];
  unmatched: Item[];
};

export type Write = Change & {
  error: { code: string; message: string } | null;
};

export type Run = {
  writes: Write[];
  unmatched: Item[];
};

type FieldProblem = {
  path: string;
  message: string;
};

export class ApiError extends Error {
  readonly fields: FieldProblem[];

  constructor(message: string, fields: FieldProblem[] = []) {
    super(message);
    this.fields = fields;
  }
}

async function request<T>(path: string, options?: RequestInit): Promise<T> {
  const response = await fetch(`/api/v1${path}`, options);
  if (!response.ok) {
    const body = await response.json().catch(() => null);
    throw new ApiError(body?.message ?? `The request failed with status ${response.status}`, body?.fields);
  }
  return response.status === 204 ? (undefined as T) : response.json();
}

function send<T>(method: string, path: string, body?: unknown) {
  return request<T>(path, {
    method,
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
}

export function listProviders() {
  return request<Provider[]>("/providers");
}

export function listSettings(provider: string) {
  return request<ConfigurationField[]>(`/providers/${encodeURIComponent(provider)}/settings`);
}

export function listConnections() {
  return request<Connection[]>("/connections");
}

export function createConnection(connection: NewConnection) {
  return send<Connection>("POST", "/connections", connection);
}

export function renameConnection(connection: string, displayName: string) {
  return send<Connection>("PATCH", `/connections/${encodeURIComponent(connection)}`, { displayName });
}

export function getConfiguration(connection: string) {
  return request<Configuration>(`/connections/${encodeURIComponent(connection)}/configuration`);
}

export function reconfigureConnection(connection: string, settings: Record<string, string>) {
  return send<void>("PUT", `/connections/${encodeURIComponent(connection)}/configuration`, { settings });
}

export function deleteConnection(connection: string) {
  return request<void>(`/connections/${encodeURIComponent(connection)}`, { method: "DELETE" });
}

export function listSources(connection: string) {
  return request<Source[]>(`/connections/${encodeURIComponent(connection)}/sources`);
}

export function discoverSources(connection: string) {
  return send<Source[]>("POST", `/connections/${encodeURIComponent(connection)}/discovery`);
}

export function getSource(source: string) {
  return request<Source>(`/sources/${encodeURIComponent(source)}`);
}

export function listItems(source: string, browse: Browse, signal?: AbortSignal) {
  const query = new URLSearchParams(Object.entries(browse).filter(([, value]) => value));
  return request<ItemPage>(`/sources/${encodeURIComponent(source)}/items?${query}`, { signal });
}

export function startScan(source: string) {
  return send<Scan>("POST", `/sources/${encodeURIComponent(source)}/scans`);
}

export function getLatestScan(source: string) {
  return request<Scan | null>(`/sources/${encodeURIComponent(source)}/scans/latest`);
}

export function previewSync(route: Route) {
  return send<Plan>("POST", "/sync/preview", route);
}

export function runSync(route: Route) {
  return send<Run>("POST", "/sync/runs", route);
}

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

export type Connection = {
  id: string;
  providerId: string;
  displayName: string;
  createdAt: string;
};

export type Source = {
  key: string;
  name: string;
};

export type Item = {
  key: string;
  title: string;
  references: string[];
  completed: boolean;
};

export type Library = {
  connection: string;
  source: string;
};

export type Route = {
  source: Library;
  destination: Library;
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

async function request<T>(path: string, options?: RequestInit): Promise<T> {
  const response = await fetch(`/api/v1${path}`, options);
  if (!response.ok) {
    const body = await response.json().catch(() => null);
    throw new Error(body?.message ?? `The request failed with status ${response.status}`);
  }
  return response.status === 204 ? (undefined as T) : response.json();
}

function post<T>(path: string, body: unknown) {
  return request<T>(path, {
    method: "POST",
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
  return post<Connection>("/connections", connection);
}

export function deleteConnection(connection: string) {
  return request<void>(`/connections/${encodeURIComponent(connection)}`, { method: "DELETE" });
}

export function listSources(connection: string) {
  return request<Source[]>(`/connections/${encodeURIComponent(connection)}/sources`);
}

export function listItems(connection: string, source: string) {
  return request<Item[]>(`/connections/${encodeURIComponent(connection)}/sources/${encodeURIComponent(source)}/items`);
}

export function previewSync(route: Route) {
  return post<Plan>("/sync/preview", route);
}

export function runSync(route: Route) {
  return post<Run>("/sync/runs", route);
}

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
  return response.json();
}

export function listConnections() {
  return request<Connection[]>("/connections");
}

export function listSources(connection: string) {
  return request<Source[]>(`/connections/${encodeURIComponent(connection)}/sources`);
}

export function listItems(connection: string, source: string) {
  return request<Item[]>(`/connections/${encodeURIComponent(connection)}/sources/${encodeURIComponent(source)}/items`);
}

function post<T>(path: string, body: unknown) {
  return request<T>(path, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
}

export function previewSync(route: Route) {
  return post<Plan>("/sync/preview", route);
}

export function runSync(route: Route) {
  return post<Run>("/sync/runs", route);
}

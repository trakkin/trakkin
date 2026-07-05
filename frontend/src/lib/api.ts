export type Connection = {
  id: string;
  name: string;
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

export type Plan = {
  changes: { item: Item; destination: Item }[];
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

export function previewSync(source: Library, destination: Library) {
  return request<Plan>("/sync/preview", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ source, destination }),
  });
}

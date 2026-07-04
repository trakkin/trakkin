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

async function get<T>(path: string): Promise<T> {
  const response = await fetch(`/api/v1${path}`);
  if (!response.ok) {
    const body = await response.json().catch(() => null);
    throw new Error(body?.message ?? `The request failed with status ${response.status}`);
  }
  return response.json();
}

export function listConnections() {
  return get<Connection[]>("/connections");
}

export function listSources(connection: string) {
  return get<Source[]>(`/connections/${encodeURIComponent(connection)}/sources`);
}

export function listItems(connection: string, source: string) {
  return get<Item[]>(`/connections/${encodeURIComponent(connection)}/sources/${encodeURIComponent(source)}/items`);
}

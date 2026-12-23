import type { ErrorResponse, FieldProblemResponse } from "#/lib/api/generated/client.ts";
import { serverHref } from "#/lib/api/paths.ts";
import { clearSession, consumeActivity, sessionRequest } from "#/lib/state/session.ts";

export class ApiRequestError extends Error {
  readonly status: number;
  readonly code: string;
  readonly fieldProblems: FieldProblemResponse[];

  constructor(status: number, body: ErrorResponse) {
    super(body.message);
    this.name = "ApiRequestError";
    this.status = status;
    this.code = body.code;
    this.fieldProblems = body.fieldProblems;
  }
}

export function getErrorMessage(error: unknown, fallback: string): string {
  if (error instanceof ApiRequestError && error.fieldProblems[0]) {
    return `${error.message}: ${error.fieldProblems[0].message}`;
  }
  return error instanceof Error && error.message ? error.message : fallback;
}

function isErrorBody(value: unknown): value is ErrorResponse {
  if (
    !value ||
    typeof value !== "object" ||
    !("code" in value) ||
    typeof value.code !== "string" ||
    !("message" in value) ||
    typeof value.message !== "string" ||
    !("fieldProblems" in value) ||
    !Array.isArray(value.fieldProblems)
  )
    return false;
  return value.fieldProblems.every(
    (problem: unknown) =>
      problem !== null &&
      typeof problem === "object" &&
      "path" in problem &&
      typeof problem.path === "string" &&
      "code" in problem &&
      typeof problem.code === "string" &&
      "message" in problem &&
      typeof problem.message === "string",
  );
}

async function request(path: string, options: RequestInit = {}) {
  const session = sessionRequest();
  const headers = new Headers();
  const supplied = options.headers;
  const pairs = supplied instanceof Headers || Array.isArray(supplied) ? supplied : Object.entries(supplied ?? {});
  for (const [name, value] of pairs) headers.set(name, value);
  if (session.user) {
    headers.set("x-trakkin-user", session.user.id);
    if (typeof document !== "undefined" && !consumeActivity()) headers.set("x-trakkin-background", "true");
  }
  const signal = options.signal ? AbortSignal.any([options.signal, session.signal]) : session.signal;
  signal.throwIfAborted();
  const response = await fetch(serverHref(path), { ...options, headers, signal });
  signal.throwIfAborted();
  const mediaType = response.headers.get("content-type")?.split(";", 1)[0].trim().toLowerCase();
  const isJson = mediaType === "application/json" || Boolean(mediaType?.endsWith("+json"));
  if (response.status === 401 && session.user) {
    clearSession();
    signal.throwIfAborted();
  }
  if (!response.ok) {
    const payload: unknown = isJson ? await response.json().catch(() => null) : undefined;
    signal.throwIfAborted();
    throw new ApiRequestError(
      response.status,
      isErrorBody(payload) ? payload : unexpectedBody(`Request failed with status ${response.status}`),
    );
  }
  return { response, signal, mediaType, isJson };
}

function unexpectedBody(message: string): ErrorResponse {
  return { code: "unexpected_response", message, fieldProblems: [] };
}

export async function generatedFetch<T>(path: string, options?: RequestInit): Promise<T> {
  const { response, signal, isJson } = await request(path, options);
  if (!isJson) throw new ApiRequestError(response.status, unexpectedBody("Expected a JSON response"));
  try {
    const payload: unknown = await response.json();
    signal.throwIfAborted();
    return payload as T;
  } catch {
    signal.throwIfAborted();
    throw new ApiRequestError(response.status, unexpectedBody("Received an invalid JSON response"));
  }
}

export async function generatedEmptyFetch<_T>(path: string, options?: RequestInit): Promise<void> {
  const { response, signal } = await request(path, options);
  const expectedEmpty = !(await response.arrayBuffer()).byteLength;
  signal.throwIfAborted();
  if (!expectedEmpty) throw new ApiRequestError(response.status, unexpectedBody("Expected an empty response"));
}

async function streamResponse(path: string, options?: RequestInit, expectedMediaType?: string): Promise<Response> {
  const { response, mediaType } = await request(path, options);
  if (!response.body || !mediaType || (expectedMediaType && mediaType !== expectedMediaType)) {
    throw new ApiRequestError(response.status, unexpectedBody("Expected a streaming response"));
  }
  return response;
}

export const generatedNdjsonFetch = <_T>(path: string, options?: RequestInit) =>
  streamResponse(path, options, "application/x-ndjson");
export const generatedEventStreamFetch = <_T>(path: string, options?: RequestInit) =>
  streamResponse(path, options, "text/event-stream");
export const generatedBinaryFetch = <_T>(path: string, options?: RequestInit) => streamResponse(path, options);
export const generatedTextFetch = <_T>(path: string, options?: RequestInit) =>
  streamResponse(path, options, "text/plain");

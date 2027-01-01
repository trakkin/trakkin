import type { FieldProblem, Problem } from "#/lib/api/generated/client.ts";
import { serverHref } from "#/lib/api/paths.ts";
import { clearSession, consumeActivity, sessionRequest } from "#/lib/state/session.ts";

export class ApiRequestError extends Error {
  readonly status: number;
  readonly code: string;
  readonly fieldProblems: FieldProblem[];

  constructor(status: number, problem: Problem) {
    super(problem.message);
    this.name = "ApiRequestError";
    this.status = status;
    this.code = problem.code;
    this.fieldProblems = problem.fieldProblems;
  }
}

export function getErrorMessage(cause: unknown, fallback: string): string {
  if (cause instanceof ApiRequestError && cause.fieldProblems[0]) {
    return `${cause.message} ${cause.fieldProblems[0].message}`;
  }
  return cause instanceof Error && cause.message ? cause.message : fallback;
}

function isProblem(value: unknown): value is Problem {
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
  const headers = new Headers(options.headers);
  if (session.user) {
    headers.set("x-trakkin-user", session.user.id);
    if (typeof document !== "undefined" && !consumeActivity()) headers.set("x-trakkin-background", "true");
  }
  const signal = options.signal ? AbortSignal.any([options.signal, session.signal]) : session.signal;
  signal.throwIfAborted();
  const response = await fetch(serverHref(path), { ...options, headers, signal });
  signal.throwIfAborted();
  const mediaType = response.headers.get("content-type")?.split(";", 1)[0].trim().toLowerCase();
  const isJson = mediaType === "application/json" || !!mediaType?.endsWith("+json");
  if (response.status === 401 && session.user) {
    clearSession();
    signal.throwIfAborted();
  }
  if (!response.ok) {
    const payload: unknown = isJson ? await response.json().catch(() => null) : undefined;
    signal.throwIfAborted();
    throw new ApiRequestError(
      response.status,
      isProblem(payload) ? payload : unexpectedBody(`The request failed with status ${response.status}.`),
    );
  }
  return { response, signal, mediaType, isJson };
}

function unexpectedBody(message: string): Problem {
  return { code: "unexpected_response", message, fieldProblems: [] };
}

export async function generatedFetch<T>(path: string, options?: RequestInit): Promise<T> {
  const { response, signal, isJson } = await request(path, options);
  if (!isJson) throw new ApiRequestError(response.status, unexpectedBody("The server did not return JSON."));
  try {
    const payload: unknown = await response.json();
    signal.throwIfAborted();
    return payload as T;
  } catch {
    signal.throwIfAborted();
    throw new ApiRequestError(response.status, unexpectedBody("The server returned invalid JSON."));
  }
}

export async function generatedEmptyFetch<_T>(path: string, options?: RequestInit): Promise<void> {
  const { response, signal } = await request(path, options);
  const expectedEmpty = !(await response.arrayBuffer()).byteLength;
  signal.throwIfAborted();
  if (!expectedEmpty)
    throw new ApiRequestError(response.status, unexpectedBody("The server returned an unexpected response body."));
}

async function streamResponse(path: string, options?: RequestInit, expectedMediaType?: string): Promise<Response> {
  const { response, mediaType } = await request(path, options);
  if (!response.body || !mediaType || (expectedMediaType && mediaType !== expectedMediaType)) {
    throw new ApiRequestError(response.status, unexpectedBody("The server did not return the requested stream."));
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

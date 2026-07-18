import type { ErrorResponse, FieldProblemResponse } from "$/lib/api/generated/client";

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
  return error instanceof Error && error.message ? error.message : fallback;
}

export async function generatedFetch<T>(path: string, options?: RequestInit): Promise<T> {
  const response = await fetch(path, options);
  const isJson = response.headers.get("content-type")?.startsWith("application/json") ?? false;
  const payload: unknown = isJson ? await response.json() : undefined;
  if (!response.ok) {
    throw new ApiRequestError(
      response.status,
      isErrorBody(payload)
        ? payload
        : { code: "unexpected_response", message: `Request failed with status ${response.status}`, fieldProblems: [] },
    );
  }
  return payload as T;
}

function isErrorBody(value: unknown): value is ErrorResponse {
  return (
    typeof value === "object" &&
    value !== null &&
    "message" in value &&
    "fieldProblems" in value &&
    Array.isArray(value.fieldProblems)
  );
}

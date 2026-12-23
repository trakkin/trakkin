import type { LogEntryResponse as LogEntry } from "#/lib/api/generated/client.ts";

function jsonObject(fields: LogEntry["fields"]): string {
  return `{${Object.entries(fields)
    .map(([name, raw]) => `${JSON.stringify(name)}:${raw}`)
    .join(",")}}`;
}

function jsonSpans(spans: NonNullable<LogEntry["spans"]>): string {
  return `[${spans.map(jsonObject).join(",")}]`;
}

export function logJson({ timestamp, level, target, fields, span, spans }: LogEntry): string {
  return jsonObject({
    timestamp: JSON.stringify(timestamp),
    level: JSON.stringify(level),
    target: JSON.stringify(target),
    fields: jsonObject(fields),
    ...(span ? { span: jsonObject(span) } : {}),
    ...(spans?.length ? { spans: jsonSpans(spans) } : {}),
  });
}

const ansiSequence = new RegExp(`${String.fromCharCode(27)}\\[[0-?]*[ -/]*[@-~]`, "g");

function display(raw: string): string {
  if (!raw.startsWith('"')) return raw;
  const text = JSON.parse(raw) as string;
  return text.replaceAll(ansiSequence, "");
}

export function messageFor(entry: LogEntry): string {
  return display(entry.fields.message ?? "undefined");
}

export function searchableText(entry: LogEntry): string {
  return `${messageFor(entry)} ${logJson(entry)}`.toLocaleLowerCase();
}

export function inlineFields(entry: LogEntry): Array<[string, string]> {
  const fields = Object.entries(entry.fields).filter(([key]) => key !== "message");
  const span = Object.entries(entry.span ?? {}).map(([name, raw]): [string, string] => [`span.${name}`, raw]);
  const spans: Array<[string, string]> = entry.spans?.length ? [["spans", jsonSpans(entry.spans)]] : [];
  return [...fields, ...span, ...spans].map(([name, raw]) => {
    const value = display(raw);
    return [name, raw.startsWith('"') && /\s/.test(value) ? JSON.stringify(value) : value];
  });
}

export function logTimestamp(value: string) {
  const date = new Date(value);
  if (!Number.isFinite(date.valueOf())) return { date: "", time: value, precision: "" };
  const [day, time] = date.toISOString().split("T");
  return { date: `${day} `, time: time.slice(0, 8), precision: time.slice(8) };
}

export function levelClass(level: string): string {
  switch (level.toUpperCase()) {
    case "ERROR":
      return "text-danger";
    case "WARN":
      return "text-warning";
    case "INFO":
      return "text-info";
    case "DEBUG":
      return "text-text-secondary";
    default:
      return "text-text-muted";
  }
}

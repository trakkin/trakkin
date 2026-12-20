import { Cron } from "croner";

export type CronField = { label: string; title?: string; min: number; max: number; choices?: readonly string[] };

export const defaultCronParts = ["0", "*", "*", "*", "*"] as const;
export const cronFields: readonly CronField[] = [
  { label: "Minute", min: 0, max: 59 },
  { label: "Hour", min: 0, max: 23 },
  { label: "Day", title: "Day of month", min: 1, max: 31 },
  {
    label: "Month",
    min: 1,
    max: 12,
    choices: ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"],
  },
  { label: "Weekday", min: 0, max: 6, choices: ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"] },
];

export function cronParts(expression: string): string[] | undefined {
  const parts = expression.trim().split(/\s+/);
  return parts.length === cronFields.length ? parts : undefined;
}

export function cronPreview(expression: string, now = new Date()) {
  if (!cronParts(expression) || expression.length > 256) return;
  try {
    const cron = new Cron(expression.trim(), { mode: "5-part", timezone: "UTC", domAndDow: false });
    return { description: cron.describe(), next: cron.nextRun(now) };
  } catch {
    return;
  }
}

export function cronFieldCountError(expression: string): string {
  return !expression.trim() || cronParts(expression) ? "" : "Enter five cron fields.";
}

export function updateCronPart(parts: readonly string[], index: number, value: string): string {
  return parts.map((part, position) => (position === index ? value : part)).join(" ");
}

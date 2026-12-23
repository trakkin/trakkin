import type { HexBytes, Signed64 } from "#/lib/api/generated/client.ts";

const signed64Min = -(1n << 63n);
const signed64Max = (1n << 63n) - 1n;

export function parseSigned64(text: string): Signed64 | undefined {
  if (!/^(0|-?[1-9][0-9]{0,18})$/.test(text)) return;
  const value = BigInt(text);
  if (value >= signed64Min && value <= signed64Max) return text;
}

export function normalizeDecimal(text: string): string | undefined {
  const input = text.trim();
  if (input.length > 64) return;
  const parts = /^([+-]?)([0-9]*)(?:\.([0-9]*))?$/.exec(input);
  if (!parts) return;
  const [, sign, integer, fraction = ""] = parts;
  if (!integer && !fraction) return;
  const whole = integer.replace(/^0+/, "") || "0";
  const decimals = fraction.replace(/0+$/, "");
  if (decimals.length > 28 || BigInt(whole + decimals) >= 1n << 96n) return;
  if (whole === "0" && !decimals) return "0";
  return (sign === "-" ? "-" : "") + whole + (decimals ? `.${decimals}` : "");
}

export function parseCalendarDate(text: string): string | undefined {
  const value = text.trim();
  const date = new Date(`${value}T00:00:00Z`);
  return Number.isFinite(date.valueOf()) && date.toISOString().slice(0, 10) === value ? value : undefined;
}

export function parseHexBytes(text: string): HexBytes | undefined {
  const normalized = text.toLowerCase();
  if (normalized.length % 2 === 0 && !/[^0-9a-f]/.test(normalized)) return normalized;
}

export function utf8Hex(text: string): HexBytes {
  return Array.from(new TextEncoder().encode(text), (byte) => byte.toString(16).padStart(2, "0")).join("");
}

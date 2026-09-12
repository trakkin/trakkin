import type { HexBytes, Signed64 } from "$/lib/api/generated/client";

const signed64Min = -(1n << 63n);
const signed64Max = (1n << 63n) - 1n;

export function parseSigned64(text: string): Signed64 | undefined {
  if (!/^(0|-?[1-9][0-9]{0,18})$/.test(text)) return;
  const value = BigInt(text);
  if (value >= signed64Min && value <= signed64Max) return text;
}

export function parseHexBytes(text: string): HexBytes | undefined {
  const normalized = text.toLowerCase();
  if (normalized.length % 2 === 0 && !/[^0-9a-f]/.test(normalized)) return normalized;
}

export function utf8Hex(text: string): HexBytes {
  return Array.from(new TextEncoder().encode(text), (byte) => byte.toString(16).padStart(2, "0")).join("");
}

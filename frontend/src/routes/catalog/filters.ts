import type { FilterType } from "#/lib/api/generated/client.ts";
import { normalizeDecimal, parseCalendarDate, parseHexBytes, parseSigned64 } from "#/lib/api/scalars.ts";

export const limits = { bytes: 4096, fields: 32, values: 100 };

export function parseValue(type: FilterType, input: string): string {
  const value = input.trim();
  switch (type) {
    case "integer":
    case "timestamp":
      if (!parseSigned64(value)) throw new Error("Enter a whole number.");
      return value;
    case "decimal": {
      const decimal = normalizeDecimal(value);
      if (!decimal) throw new Error("Enter a decimal number.");
      return decimal;
    }
    case "bytes": {
      const hex = parseHexBytes(value);
      if (!hex) throw new Error("Enter hexadecimal bytes.");
      return hex;
    }
    case "date": {
      if (!parseCalendarDate(value)) throw new Error("Enter a date as YYYY-MM-DD.");
      return value;
    }
    default:
      return input;
  }
}

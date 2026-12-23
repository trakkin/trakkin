import type {
  AdapterField,
  AdapterSetting,
  ScalarValue,
  ConnectionInspection,
  ReconfigureConnectionInput,
} from "#/lib/api/connections.ts";
import { parseHexBytes, parseSigned64, utf8Hex } from "#/lib/api/scalars.ts";

export type FieldDrafts = Record<string, string>;
export type FieldResult<Value> = { value: Value; missing: string[] } | { value?: undefined; missing: string[] };

export function valueToDraft(value: ScalarValue | null | undefined): string | undefined {
  if (!value) return;
  return String(value.value);
}

export function fieldValue(field: AdapterField, drafts: FieldDrafts, configuration = false): string {
  return drafts[field.key] ?? (configuration && field.secret ? "" : (valueToDraft(field.defaultValue) ?? ""));
}

export function fieldItems(field: AdapterField) {
  if (field.options.length > 0) {
    return field.options.flatMap((option) => {
      const value = valueToDraft(option.value);
      return value === undefined ? [] : [{ value, label: option.displayName }];
    });
  }
  return field.valueKind === "boolean"
    ? [
        { value: "true", label: "Yes" },
        { value: "false", label: "No" },
      ]
    : [];
}

export function adapterValue(field: AdapterField, raw: string): ScalarValue {
  switch (field.valueKind) {
    case "integer":
    case "timestamp": {
      const value = parseSigned64(raw.trim());
      if (value === undefined) throw new Error(`${field.displayName} must be a signed 64-bit integer`);
      return { kind: field.valueKind === "integer" ? "integer" : "timestampMilliseconds", value };
    }
    case "boolean":
      return { kind: "boolean", value: raw === "true" };
    case "bytes":
      return { kind: "bytes", value: hexField(field, raw) };
    case "decimal":
      return { kind: "decimal", value: raw };
    default:
      return { kind: "text", value: raw };
  }
}

function hexField(field: AdapterField, text: string): string {
  const value = parseHexBytes(text.trim());
  if (value === undefined) throw new Error(`${field.displayName} must be hexadecimal (two digits per byte)`);
  return value;
}

export function authenticationInput(fields: AdapterField[], drafts: FieldDrafts): FieldResult<AdapterSetting[]> {
  const missing = fields
    .filter((field) => field.required && !fieldValue(field, drafts).trim())
    .map((field) => field.key);
  if (missing.length) return { missing };
  return {
    missing,
    value: fields.flatMap((field) => {
      const raw = fieldValue(field, drafts);
      return raw === "" && !field.required ? [] : [{ key: field.key, value: adapterValue(field, raw) }];
    }),
  };
}

export function configurationInput(
  inspection: ConnectionInspection,
  drafts: FieldDrafts,
): FieldResult<ReconfigureConnectionInput> {
  const missing = inspection.fields
    .filter(
      (field) =>
        field.required &&
        !fieldValue(field, drafts, true).trim() &&
        !(field.secret && inspection.configuredSecretKeys.includes(field.key)),
    )
    .map((field) => field.key);
  if (missing.length) return { missing };
  return {
    missing,
    value: {
      settings: inspection.fields.flatMap((field) => {
        if (field.secret) return [];
        const raw = fieldValue(field, drafts, true);
        return raw === "" && !field.required ? [] : [{ key: field.key, value: adapterValue(field, raw) }];
      }),
      secretPatches: inspection.fields.flatMap((field) => {
        if (!field.secret) return [];
        const raw = fieldValue(field, drafts, true);
        return raw === ""
          ? []
          : [{ key: field.key, value: field.valueKind === "bytes" ? hexField(field, raw) : utf8Hex(raw) }];
      }),
    },
  };
}

export function inspectionDrafts(inspection: ConnectionInspection): FieldDrafts {
  return Object.fromEntries(inspection.settings.map((setting) => [setting.key, valueToDraft(setting.value) ?? ""]));
}

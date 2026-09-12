import type {
  AdapterConfigurationFieldResponse,
  ScalarValueDto,
  ConnectionInspectionResponse,
  ReconfigureConnectionRequest,
} from "$/lib/api/generated/client";
import { parseHexBytes, parseSigned64, utf8Hex } from "$/lib/api/scalars";

export type FieldDrafts = Record<string, string>;

export function valueToDraft(value: ScalarValueDto | null | undefined): string | undefined {
  if (!value) return;
  return String(value.value);
}

export function fieldValue(field: AdapterConfigurationFieldResponse, drafts: FieldDrafts): string {
  return drafts[field.key] ?? (field.secret ? "" : (valueToDraft(field.defaultValue) ?? ""));
}

export function fieldItems(field: AdapterConfigurationFieldResponse) {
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

export function adapterValue(field: AdapterConfigurationFieldResponse, raw: string): ScalarValueDto {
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

function hexField(field: AdapterConfigurationFieldResponse, text: string): string {
  const value = parseHexBytes(text.trim());
  if (value === undefined) throw new Error(`${field.displayName} must be hexadecimal (two digits per byte)`);
  return value;
}

export function configurationInput(
  inspection: ConnectionInspectionResponse,
  drafts: FieldDrafts,
): { value?: ReconfigureConnectionRequest; missing: string[] } {
  const missing = inspection.fields
    .filter(
      (field) =>
        field.required &&
        !fieldValue(field, drafts).trim() &&
        !(field.secret && inspection.configuredSecretKeys.includes(field.key)),
    )
    .map((field) => field.key);
  if (missing.length) return { missing };
  return {
    missing,
    value: {
      settings: inspection.fields.flatMap((field) => {
        if (field.secret) return [];
        const raw = fieldValue(field, drafts);
        return raw === "" && !field.required ? [] : [{ key: field.key, value: adapterValue(field, raw) }];
      }),
      secretPatches: inspection.fields.flatMap((field) => {
        if (!field.secret) return [];
        const raw = fieldValue(field, drafts);
        return raw === ""
          ? []
          : [{ key: field.key, value: field.valueKind === "bytes" ? hexField(field, raw) : utf8Hex(raw) }];
      }),
    },
  };
}

export function inspectionDrafts(inspection: ConnectionInspectionResponse): FieldDrafts {
  return Object.fromEntries(inspection.settings.map((setting) => [setting.key, valueToDraft(setting.value) ?? ""]));
}

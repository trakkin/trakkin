import assert from "node:assert/strict";
import { test } from "node:test";
import type { ConfigurationField, ConnectionInspection } from "#/lib/api/generated/client.ts";
import {
  configurationValue,
  authenticationInput,
  configurationInput,
  fieldValue,
  inspectionDrafts,
  valueToDraft,
} from "#/routes/integrations/connections/fields.ts";

const field: ConfigurationField = {
  key: "name",
  displayName: "Name",
  valueKind: "text",
  required: true,
  secret: false,
  defaultValue: null,
  options: [],
  optionsOnly: false,
  placeholder: "",
};

test("sign-in requires a value for each required field", () => {
  assert.deepEqual(authenticationInput([field], { name: "  " }), { missing: ["name"] });
});

test("an optional sign-in field can use its default, override it or omit it", () => {
  const client = { ...field, key: "client_id", required: false, defaultValue: { kind: "text" as const, value: "app" } };
  const input = (drafts: Record<string, string>) => authenticationInput([client], drafts).value;
  assert.deepEqual(input({}), [{ key: client.key, value: client.defaultValue }]);
  assert.deepEqual(input({ client_id: "custom" }), [{ key: client.key, value: { kind: "text", value: "custom" } }]);
  assert.deepEqual(input({ client_id: "" }), []);
});

test("configuration omits blank saved secrets and never uses a secret default", () => {
  const secret = { ...field, key: "token", secret: true, defaultValue: { kind: "text" as const, value: "hidden" } };
  const inspection: ConnectionInspection = {
    fields: [field, secret],
    settings: [{ key: "name", value: { kind: "text", value: "Saved" } }],
    configuredSecretKeys: ["token"],
    fieldProblems: [],
    authenticationMethods: [],
  };
  assert.equal(fieldValue(secret, {}, true), "");
  assert.deepEqual(configurationInput(inspection, inspectionDrafts(inspection)), {
    missing: [],
    value: { settings: inspection.settings, secretPatches: [] },
  });
  assert.deepEqual(configurationInput({ ...inspection, configuredSecretKeys: [] }, { name: "Saved" }), {
    missing: ["token"],
  });
  assert.deepEqual(configurationInput(inspection, { name: "Saved", token: "new" }).value?.secretPatches, [
    { key: "token", value: "6e6577" },
  ]);
});

test("configuration drafts preserve full-width integers, decimal precision and arbitrary bytes", () => {
  for (const [valueKind, kind] of [
    ["integer", "integer"],
    ["timestamp", "timestamp_milliseconds"],
  ] as const) {
    for (const value of ["9223372036854775807", "-9223372036854775808", "9007199254740993"]) {
      const wire = { kind, value };
      assert.deepEqual(configurationValue({ ...field, valueKind }, valueToDraft(wire)!), wire);
    }
    for (const raw of ["1.5", "NaN", "", "1e3", "01", "-0", "9223372036854775808", "-9223372036854775809"]) {
      assert.throws(() => configurationValue({ ...field, valueKind }, raw), /Name must be a signed 64-bit integer/);
    }
  }
  assert.deepEqual(configurationValue({ ...field, valueKind: "boolean" }, "false"), { kind: "boolean", value: false });
  assert.deepEqual(configurationValue({ ...field, valueKind: "decimal" }, "1.2300"), {
    kind: "decimal",
    value: "1.2300",
  });
  const bytes = { kind: "bytes" as const, value: "0080ffe282" };
  assert.deepEqual(configurationValue({ ...field, valueKind: "bytes" }, valueToDraft(bytes)!), bytes);
  assert.throws(() => configurationValue({ ...field, valueKind: "bytes" }, "800"), /must be hexadecimal/);
  assert.deepEqual(
    configurationInput(
      {
        fields: [{ ...field, valueKind: "bytes", secret: true }],
        settings: [],
        configuredSecretKeys: [],
        authenticationMethods: [],
        fieldProblems: [],
      },
      { name: "0080FFE282" },
    ).value?.secretPatches,
    [{ key: "name", value: "0080ffe282" }],
  );
});

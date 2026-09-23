export function configurationInspection(revision: string) {
  return {
    fields: [
      {
        ...adapterField("revision", "Catalog revision"),
        defaultValue: { kind: "text", value: "v1" },
        options: [
          { displayName: "Revision v1", value: { kind: "text", value: "v1" } },
          { displayName: "Revision v2", value: { kind: "text", value: "v2" } },
        ],
      },
      { ...adapterField("api_token", "API token"), secret: true },
    ],
    settings: [{ key: "revision", value: { kind: "text", value: revision } }],
    configuredSecretKeys: ["api_token"],
    fieldProblems: [],
  };
}

function adapterField(key: string, displayName: string) {
  return {
    key,
    displayName,
    valueKind: "text",
    required: true,
    secret: false,
    placeholder: "",
    defaultValue: null,
    options: [],
  };
}

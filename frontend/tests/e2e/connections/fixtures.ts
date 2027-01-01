import type { AdapterField, AuthenticationStep, ConnectionInspection } from "#/lib/api/connections.ts";

export const authenticationId = "77777777-7777-7777-7777-777777777777";

export const deletionImpact = {
  sourceCount: "0",
  discoveryCount: "0",
  activeDiscoveryCount: "0",
  authenticationSessionCount: "0",
};

export function adapterField(key: string, displayName: string, overrides: Partial<AdapterField> = {}): AdapterField {
  return {
    key,
    displayName,
    valueKind: "text",
    required: true,
    secret: false,
    placeholder: "",
    defaultValue: null,
    options: [],
    optionsOnly: false,
    ...overrides,
  };
}

export function inspection(overrides: Partial<ConnectionInspection> = {}): ConnectionInspection {
  return {
    fields: [],
    settings: [],
    configuredSecretKeys: [],
    fieldProblems: [],
    authenticationMethods: [],
    ...overrides,
  };
}

export const signInMethod = {
  key: "fixture_prompt",
  displayName: "Fixture prompt",
  interactions: [],
  fields: [adapterField("account_name", "Account name")],
};

export function savedConfiguration(revision: string) {
  return inspection({
    fields: [
      adapterField("revision", "Catalog revision", {
        options: ["v1", "v2"].map((value) => ({ displayName: `Revision ${value}`, value: { kind: "text", value } })),
      }),
      adapterField("api_token", "API token", { secret: true }),
    ],
    settings: [{ key: "revision", value: { kind: "text", value: revision } }],
    configuredSecretKeys: ["api_token"],
  });
}

export function signIn(overrides: Partial<AuthenticationStep> = {}): AuthenticationStep {
  return {
    id: authenticationId,
    status: "waiting",
    accounts: [],
    retryAfter: { seconds: "0", nanoseconds: 0 },
    prompt: {
      message: "Complete authentication with the provider.",
      verificationUrl: "",
      userCode: "",
      fields: [],
    },
    ...overrides,
  };
}

export function promptedSignIn(...fields: AdapterField[]) {
  const prompt = { message: "Enter the requested values.", verificationUrl: "", userCode: "", fields };
  return signIn({ status: "inputRequired", retryAfter: null, prompt });
}

export function completedSignIn() {
  const accounts = [{ key: { namespace: "fixture", value: "account/alex" }, displayName: "Alex" }];
  return signIn({ status: "completed", accounts, retryAfter: null, prompt: null });
}

import type { ConfigurationField, AuthenticationStep, ConnectionInspection } from "#/lib/api/generated/client.ts";

export const authenticationId = "77777777-7777-7777-7777-777777777777";

export const deletionImpact = {
  libraryCount: 0,
  discoveryCount: 0,
  activeDiscoveryCount: 0,
  authenticationSessionCount: 0,
};

export function configurationField(
  key: string,
  displayName: string,
  overrides: Partial<ConfigurationField> = {},
): ConfigurationField {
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
  fields: [configurationField("account_name", "Account name")],
};

export function savedConfiguration(revision: string) {
  return inspection({
    fields: [
      configurationField("revision", "Catalog revision", {
        options: ["v1", "v2"].map((value) => ({ displayName: `Revision ${value}`, value: { kind: "text", value } })),
      }),
      configurationField("api_token", "API token", { secret: true }),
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
    retryAfterMilliseconds: 0,
    prompt: {
      message: "Complete authentication with the provider.",
      verificationUrl: "",
      userCode: "",
      fields: [],
    },
    ...overrides,
  };
}

export function promptedSignIn(...fields: ConfigurationField[]) {
  const prompt = { message: "Enter the requested values.", verificationUrl: "", userCode: "", fields };
  return signIn({ status: "input_required", retryAfterMilliseconds: null, prompt });
}

export function completedSignIn() {
  const accounts = [{ key: { namespace: "fixture", value: "account/alex" }, displayName: "Alex" }];
  return signIn({ status: "completed", accounts, retryAfterMilliseconds: null, prompt: null });
}

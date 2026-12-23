import { authenticationId, connectionId } from "#tests/support/api.ts";

export function deletionImpact() {
  return {
    connectionId,
    sourceCount: "0",
    discoveryCount: "0",
    activeDiscoveryCount: "0",
    authenticationSessionCount: "0",
  };
}

export function authenticationInspection() {
  return {
    fields: [],
    settings: [],
    configuredSecretKeys: [],
    fieldProblems: [],
    authenticationMethods: [
      {
        key: "fixture_prompt",
        displayName: "Fixture prompt",
        interactions: [],
        fields: [adapterField("account_name", "Account name")],
      },
    ],
  };
}

export function configuredAuthenticationInspection() {
  return {
    fields: [adapterField("service_url", "Service URL")],
    settings: [],
    configuredSecretKeys: [],
    fieldProblems: [],
    authenticationMethods: [
      {
        key: "provider/device",
        displayName: "Sign in",
        interactions: [],
        fields: [],
      },
    ],
  };
}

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
    authenticationMethods: [],
  };
}

export function inputRequiredAuthentication() {
  return {
    id: authenticationId,
    status: "inputRequired",
    accounts: [],
    error: null,
    retryAfter: null,
    prompt: {
      message: "Enter the fixture verification code.",
      verificationUrl: "",
      userCode: "",
      fields: [adapterField("verification_code", "Verification code")],
    },
  };
}

export function waitingAuthentication() {
  return {
    id: authenticationId,
    status: "waiting",
    accounts: [],
    error: null,
    retryAfter: { seconds: "0", nanoseconds: 0 },
    prompt: {
      message: "Complete authentication with the provider.",
      verificationUrl: "",
      userCode: "",
      fields: [],
    },
  };
}

export function completedAuthentication() {
  return {
    id: authenticationId,
    status: "completed",
    accounts: [{ key: { namespace: "fixture", value: "account/alex" }, displayName: "Alex" }],
    error: null,
    retryAfter: null,
    prompt: null,
  };
}

export function adapterField(key: string, displayName: string) {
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
  };
}

import type { Session } from "#/lib/api/generated/client.ts";

export const administrator = { id: "00000000-0000-0000-0000-000000000001", name: "Alex", admin: true };

export function session(overrides: Partial<Session> = {}): Session {
  return {
    user: administrator,
    setupRequired: false,
    authenticationDisabled: false,
    canDisableAuthentication: false,
    password: true,
    oidc: false,
    ...overrides,
  };
}

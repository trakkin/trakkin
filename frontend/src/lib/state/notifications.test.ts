import assert from "node:assert/strict";
import { test } from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { notificationState } from "#/lib/state/notifications.ts";
import { clearSession, setSession } from "#/lib/state/session.ts";

test("notification controls share polling and discard late responses after a session change", async () => {
  const firstUser = "00000000-0000-0000-0000-000000000001";
  const signIn = (id: string) =>
    setSession({
      user: { id, name: "Reader", admin: false },
      setupRequired: false,
      authenticationDisabled: false,
      canDisableAuthentication: false,
      password: true,
      oidc: false,
    });
  signIn(firstUser);
  const originalFetch = globalThis.fetch;
  const family = "11111111-1111-4111-8111-111111111111";
  const another = "22222222-2222-4222-8222-222222222222";
  const requested: string[] = [];
  const snapshots: string[][] = [];
  let releaseFamily!: () => void;
  const familyResponse = new Promise<void>((resolve) => {
    releaseFamily = resolve;
  });
  globalThis.fetch = async (_url, options) => {
    const user = new Headers(options?.headers).get("x-trakkin-user")!;
    requested.push(user);
    if (user === family) await familyResponse;
    return new Response(JSON.stringify([{ id: user, title: user }]), {
      headers: { "content-type": "application/json" },
    });
  };
  const first = notificationState.subscribe((value) => snapshots.push(value.notices.map((notice) => notice.id)));
  const second = notificationState.subscribe(() => {});
  try {
    await delay(10);
    assert.deepEqual(requested, [firstUser], "two controls must share the initial request");
    signIn(family);
    await delay(0);
    signIn(another);
    await delay(10);
    assert.deepEqual(snapshots.at(-1), [another]);
    releaseFamily();
    await delay(10);
    assert.deepEqual(snapshots.at(-1), [another], "an old user response cannot replace current notices");
    assert.deepEqual(requested, [firstUser, family, another]);
  } finally {
    first();
    second();
    releaseFamily();
    clearSession();
    globalThis.fetch = originalFetch;
  }
});

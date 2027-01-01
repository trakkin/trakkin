import assert from "node:assert/strict";
import { test } from "node:test";
import { notificationState } from "#/lib/state/notifications.ts";
import { clearSession, setSession } from "#/lib/state/session.ts";
import { session } from "#tests/support/session.ts";

test("notification controls share their requests and ignore answers for the previous user", async (context) => {
  Object.assign(globalThis, {
    document: Object.assign(new EventTarget(), { hidden: false }),
    window: new EventTarget(),
  });
  const signIn = (id: string) => setSession(session({ user: { id, name: "Reader", admin: false } }));
  const settle = () => new Promise<void>((resolve) => setImmediate(resolve));
  const answers = new Map(["first", "second", "third"].map((id) => [id, Promise.withResolvers<void>()]));
  const requests: string[] = [];
  context.mock.method(globalThis, "fetch", async (_path: string, options: RequestInit) => {
    const user = new Headers(options.headers).get("x-trakkin-user")!;
    requests.push(user);
    await answers.get(user)!.promise;
    return Response.json([{ id: user }]);
  });
  const answer = async (id: string) => {
    answers.get(id)!.resolve();
    await settle();
  };
  let shown: string[] = [];
  signIn("first");
  const controls = [
    notificationState.subscribe(({ notices }) => (shown = notices.map(({ id }) => id))),
    notificationState.subscribe(() => {}),
  ];
  context.after(() => {
    for (const unsubscribe of controls) unsubscribe();
    clearSession();
  });
  await answer("first");
  assert.deepEqual(shown, ["first"]);
  signIn("second");
  await settle();
  signIn("third");
  await answer("third");
  await answer("second");
  assert.deepEqual(shown, ["third"]);
  assert.deepEqual(requests, ["first", "second", "third"]);
});

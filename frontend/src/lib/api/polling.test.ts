import assert from "node:assert/strict";
import { test } from "node:test";
import { ApiRequestError } from "#/lib/api/client.ts";
import { abortableDelay, pollTask } from "#/lib/api/polling.ts";

test("cancellation stops polling before another request", async (context) => {
  context.mock.timers.enable({ apis: ["setTimeout"] });
  const controller = new AbortController();
  const reason = new Error("Stopped");
  let requests = 0;
  const pending = pollTask<{ id: string; terminal: boolean }>(
    { id: "task", terminal: false },
    async () => {
      requests += 1;
      return { id: "task", terminal: true };
    },
    { signal: controller.signal, interval: 250, finished: (task) => task.terminal },
  );
  const rejected = assert.rejects(pending, (error: unknown) => error === reason);
  controller.abort(reason);
  await rejected;
  context.mock.timers.tick(250);
  assert.equal(requests, 0);
});

test("pre-aborted delays reject and terminal tasks do not poll", async () => {
  const controller = new AbortController();
  controller.abort("Stopped");
  await assert.rejects(abortableDelay(250, controller.signal), (error: unknown) => error === "Stopped");
  const task = { id: "done", terminal: true };
  assert.equal(
    await pollTask(task, async () => assert.fail("Terminal tasks must not poll"), {
      signal: new AbortController().signal,
      interval: 250,
      finished: (task) => task.terminal,
    }),
    task,
  );
});

test("a temporary outage resumes the same task and a permanent rejection stops polling", async (context) => {
  context.mock.timers.enable({ apis: ["setTimeout"] });
  const attempts: string[] = [];
  const pending = pollTask(
    { id: "existing", terminal: false },
    async (id) => {
      attempts.push(id);
      if (attempts.length === 1) throw new TypeError("Offline");
      if (attempts.length === 2)
        throw new ApiRequestError(503, { code: "busy", message: "Unavailable", fieldProblems: [] });
      throw new ApiRequestError(404, { code: "missing", message: "Gone", fieldProblems: [] });
    },
    { signal: new AbortController().signal, interval: 250, finished: (task) => task.terminal },
  );
  const rejected = assert.rejects(pending, { message: "Gone" });
  for (const delay of [250, 1000, 2000]) {
    context.mock.timers.tick(delay);
    await new Promise<void>((resolve) => setImmediate(resolve));
  }
  await rejected;
  assert.deepEqual(attempts, ["existing", "existing", "existing"]);
});

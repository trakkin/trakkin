import assert from "node:assert/strict";
import { test } from "node:test";
import { abortableDelay } from "$/lib/api/polling";

test("a delay ends early when it is cancelled", async (context) => {
  context.mock.timers.enable({ apis: ["setTimeout"] });
  const controller = new AbortController();
  const pending = assert.rejects(abortableDelay(250, controller.signal), (error: unknown) => error === "Stopped");
  controller.abort("Stopped");
  await pending;
  await assert.rejects(abortableDelay(250, controller.signal), (error: unknown) => error === "Stopped");
  const finished = abortableDelay(250, new AbortController().signal);
  context.mock.timers.tick(250);
  await finished;
});

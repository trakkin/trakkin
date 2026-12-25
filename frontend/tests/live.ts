import { chromium, expect } from "@playwright/test";
import { inspectMapping, pickEntry } from "./support/mappings";

const root = new URL(process.argv[2]);
if (root.protocol !== "http:" || root.hostname !== "127.0.0.1" || !root.port || !root.pathname.endsWith("/"))
  throw new Error("Expected a disposable loopback host");

const browser = await chromium.launch();
try {
  const page = await browser.newPage({ baseURL: root.href, viewport: { width: 1440, height: 960 } });
  page.setDefaultTimeout(10_000);
  const faults: string[] = [];
  page.on("pageerror", (error) => faults.push(error.message));
  page.on("request", (request) => {
    const url = new URL(request.url());
    if (url.origin === root.origin && !url.pathname.startsWith(root.pathname)) faults.push(url.pathname);
  });
  const navigation = await page.goto("catalog");
  if (!navigation?.ok()) throw new Error("Could not open the catalog");
  const head = await page.request.head("index.html");
  expect(head.status()).toBe(200);
  expect(head.headers()["cache-control"]).toBe("no-cache");
  expect(head.headers()["content-length"]).toBe(String((await navigation.body()).length));
  expect(head.headers().etag).toBe(navigation.headers().etag);
  const cached = await page.request.get("index.html", { headers: { "If-None-Match": head.headers().etag } });
  expect(cached.status()).toBe(304);
  const signIn = async (name: string, password: string) => {
    await page.getByLabel("Username").fill(name);
    await page.getByLabel("Password").fill(password);
    await page.getByRole("button", { name: "Sign in", exact: true }).click();
  };
  const account = page.getByRole("button", { name: "Account", exact: true });
  const signOut = async () => {
    await account.click();
    await page.getByRole("menuitem", { name: "Sign out" }).click();
    await expect(page).toHaveURL(new URL("activity", root).href);
    await expect(page.getByLabel("Username")).toBeVisible();
  };
  await page.getByLabel("Setup code").fill(process.env.TRAKKIN_TEST_SETUP_CODE!);
  await page.getByRole("button", { name: "Continue", exact: true }).click();
  await page.getByLabel("Username").fill("admin");
  await page.getByLabel("Password", { exact: true }).fill("testpass");
  await page.getByLabel("Confirm password").fill("testpass");
  await page.getByRole("button", { name: "Create account" }).click();
  await expect(page.getByText("No sources selected")).toBeVisible();
  await expect(account).toHaveText("admin");
  const [cookie] = await page.context().cookies();
  expect(cookie).toMatchObject({
    name: "trakkin_session",
    domain: root.hostname,
    path: root.pathname.slice(0, -1) || "/",
    httpOnly: true,
    secure: root.pathname === "/",
  });
  if (root.pathname !== "/") expect(await page.context().cookies(root.origin)).toEqual([]);
  const instance = page.getByRole("link", { name: "Administration", exact: true });
  await instance.click();
  await expect(page).toHaveURL(new URL("admin", root).href);
  await expect(page.getByText("Server healthy")).toBeVisible();
  await page.getByRole("link", { name: "Configuration", exact: true }).click();
  await expect(page).toHaveURL(new URL("admin/configuration", root).href);
  const publicUrl = page.getByRole("textbox", { name: "Public URL" });
  await expect(page.getByRole("textbox", { name: "Callback URL" })).toHaveValue(
    new URL("api/v1/auth/oidc/callback", root).href,
  );
  if (root.pathname === "/") {
    await publicUrl.fill(new URL("team/reader/", root).href);
    await page.getByRole("button", { name: "Save changes" }).click();
    await expect(page.getByRole("alert")).toContainText("Restart Trakkin");
    await page.reload();
    await expect(publicUrl).toHaveValue(new URL("team/reader", root).href);
  } else {
    await expect(publicUrl).toHaveValue(root.href.slice(0, -1));
    await expect(publicUrl).not.toBeEditable();
  }
  await page.getByRole("link", { name: "Users", exact: true }).click();
  const editor = page.getByRole("dialog");
  await page.getByRole("button", { name: "Change password" }).click();
  await editor.getByLabel("Current password").fill("testpass");
  await editor.getByLabel("New password").fill("updated password");
  await editor.getByLabel("Confirm password").fill("updated password");
  await editor.getByRole("button", { name: "Change password" }).click();
  await expect(editor).toHaveCount(0);
  await page.getByRole("button", { name: "Create account" }).click();
  await editor.getByLabel("Username").fill("Reader");
  await editor.getByLabel("Password", { exact: true }).fill("testpass");
  await editor.getByLabel("Confirm password").fill("testpass");
  await editor.getByRole("button", { name: "Create account" }).click();
  await expect(editor).toHaveCount(0);
  await expect(page.getByRole("row").filter({ hasText: "Reader" })).toBeVisible();
  await page.getByRole("link", { name: "Audit", exact: true }).click();
  await expect(
    page.getByRole("row").filter({ hasText: "Created account" }).filter({ hasText: "Reader" }),
  ).toBeVisible();
  await signOut();
  await signIn("reader", "testpass");
  await expect(account).toHaveText("Reader");
  await page.reload();
  await expect(account).toHaveText("Reader");
  await expect(page.getByRole("link", { name: "Logs" })).toHaveCount(0);
  await expect(instance).toHaveCount(0);
  await signOut();
  await signIn("admin", "updated password");
  await expect(account).toHaveText("admin");
  await page.goto("./");
  await expect(page).toHaveURL(new URL("activity", root).href);
  await page.getByRole("link", { name: "Mappings", exact: true }).click();
  await expect(page).toHaveURL(new URL("mappings", root).href);
  await page.getByRole("button", { name: "New mapping", exact: true }).click();
  const choose = editor.getByRole("button", { name: "Choose an entry" }).first();
  await pickEntry(choose, "example.left://media/123");
  await pickEntry(choose, "example.right://movie/456");
  await editor.getByRole("button", { name: "Save mapping", exact: true }).click();
  await expect(editor).toHaveCount(0);
  await page.reload();
  await page.getByRole("button", { name: "Show all mappings" }).click();
  const mapping = await inspectMapping(page, "example.right://movie/456");
  await mapping.getByRole("button", { name: "Edit mapping" }).click();
  await expect(editor.getByText("example.right://movie/456", { exact: true })).toBeVisible();
  await page.goto("admin/audit");
  await expect(page.getByText("Saved mapping")).toBeVisible();
  await page.goto("integrations/sources");
  const source = page.getByRole("listitem", { name: "https://registry.example/providers" });
  const details = source.getByRole("button", { name: "Details", exact: true });
  const interval = source.getByRole("spinbutton", { name: "Check interval (minutes)" });
  await details.click();
  await interval.fill("45");
  await source.getByRole("button", { name: "Save checks" }).click();
  await expect(page.getByText("Update checks saved.")).toBeVisible();
  await page.reload();
  await details.click();
  await expect(interval).toHaveValue("45");
  expect(faults).toEqual([]);
} finally {
  await browser.close();
}

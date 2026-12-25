import { expect, type Locator, type Page } from "@playwright/test";
import { inspector } from "#tests/support/app.ts";

export async function pickEntry(choose: Locator, reference: string) {
  await choose.click();
  const picker = choose.page().getByRole("dialog", { name: "Choose an entry" });
  await picker.getByRole("combobox", { name: "Search catalog" }).fill(reference);
  await picker.getByRole("option", { name: reference.replaceAll('"', "").trim() }).click();
  await expect(picker).toHaveCount(0);
}

export async function inspectMapping(page: Page, reference: string) {
  await page.getByRole("list", { name: "Mapping claims" }).getByRole("button", { name: reference }).click();
  return inspector(page, "Mapping");
}

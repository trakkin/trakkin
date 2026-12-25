import { expect, type Locator } from "@playwright/test";

export async function pickEntry(choose: Locator, reference: string) {
  await choose.click();
  const picker = choose.page().getByRole("dialog", { name: "Choose an entry" });
  await picker.getByRole("combobox", { name: "Search catalog" }).fill(reference);
  await picker.getByRole("option", { name: reference.replaceAll('"', "").trim() }).click();
  await expect(picker).toHaveCount(0);
}

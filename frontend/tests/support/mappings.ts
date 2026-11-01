import { expect, type Locator } from "@playwright/test";

export async function pickEntry(choose: Locator, search: string, option: RegExp = /Use reference/) {
  await choose.click();
  const picker = choose.page().getByRole("dialog", { name: "Choose an entry" });
  await picker.getByRole("combobox", { name: "Search catalog" }).fill(search);
  await picker.getByRole("option", { name: option }).click();
  await expect(picker).toHaveCount(0);
}

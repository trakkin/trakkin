import { goto } from "$app/navigation";
import { page } from "$app/state";

export function onCreateAction(ready: () => boolean, create: () => void) {
  $effect(() => {
    if (page.url.searchParams.get("create") !== "1" || !ready()) return;
    const url = new URL(page.url.href);
    url.searchParams.delete("create");
    void goto(url, { replace: true, reset: false }).then(create);
  });
}

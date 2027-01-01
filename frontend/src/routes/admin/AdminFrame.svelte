<script lang="ts">
import { page } from "$app/state";
import { PageFrame, Tabs } from "@trakkin/svelte";
import type { ComponentProps } from "svelte";
import { accessIssue, administration } from "#/lib/components/layout/navigation.ts";
import { session } from "#/lib/state/session.ts";

type Props = Pick<ComponentProps<typeof PageFrame>, "children" | "refresh">;

let { children, refresh }: Props = $props();

const views = $derived(administration.filter(({ href }) => !accessIssue(href, $session)));
const current = $derived(views.find(({ href }) => href === page.url.pathname));
</script>

<PageFrame
  title="Administration"
  documentTitle={current ? `Administration \u00b7 ${current.label}` : "Administration"}
  {refresh}
>
  <Tabs.Navigation
    label="Administration views"
    items={views}
    current={page.url.pathname}
    wrap
  />
  {@render children()}
</PageFrame>

<script lang="ts">
import { page } from "$app/state";
import { PageFrame, Tabs } from "@trakkin/svelte";
import type { ComponentProps } from "svelte";
import { accessIssue, type Section } from "#/lib/components/layout/navigation.ts";
import { session } from "#/lib/state/session.ts";

type Props = Pick<ComponentProps<typeof PageFrame>, "children" | "refresh"> & { section: Section };

let { section, refresh, children }: Props = $props();

const views = $derived(section.views.filter(({ href }) => !accessIssue(href, $session)));
const current = $derived(views.find(({ href }) => href === page.url.pathname));
</script>

<PageFrame
  title={section.title}
  documentTitle={current ? `${current.label} \u00b7 ${section.title}` : section.title}
  {refresh}
>
  {#if views.length > 1}
    <Tabs.Navigation
      label={`${section.title} views`}
      items={views}
      current={page.url.pathname}
      wrap
    />
  {/if}
  {@render children()}
</PageFrame>

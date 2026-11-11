<script lang="ts">
import type { LucideIcon } from "@lucide/svelte";
import { SectionHeading } from "@trakkin/svelte";
import type { Snippet } from "svelte";

type Props = { title: string; icon: LucideIcon; id?: string; children: Snippet };
let { title, icon, id, children }: Props = $props();
</script>

<section
  {id}
  aria-label={title}
  class="min-w-0 scroll-mt-5 space-y-3"
>
  <SectionHeading {icon}>{title}</SectionHeading>
  {@render children()}
</section>

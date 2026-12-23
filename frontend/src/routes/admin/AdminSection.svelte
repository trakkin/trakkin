<script lang="ts">
import type { LucideIcon } from "@lucide/svelte";
import { SectionHeading } from "@trakkin/svelte";
import type { Snippet } from "svelte";

type Props = { title: string; icon: LucideIcon; id?: string; actions?: Snippet; children: Snippet };
let { title, icon, id, actions, children }: Props = $props();
</script>

<section
  {id}
  aria-label={title}
  class="min-w-0 scroll-mt-5 space-y-3"
>
  <div class="flex items-center justify-between gap-3">
    <SectionHeading
      {icon}
      class="flex-1"
    >
      {title}
    </SectionHeading>
    {@render actions?.()}
  </div>
  {@render children()}
</section>

<script lang="ts">
import ExternalLink from "@lucide/svelte/icons/external-link";
import type { ItemMetadata } from "#/lib/api/generated/client.ts";

type Props = { metadata: ItemMetadata };

let { metadata }: Props = $props();

const fields = $derived(Object.entries(metadata).toSorted(([, a], [, b]) => a.label.localeCompare(b.label)));
</script>

{#if fields.length}
  <dl class="space-y-1 text-label leading-5 wrap-anywhere">
    {#each fields as [key, field] (key)}
      <div>
        <dt class="inline text-text-muted">{field.label || key}:</dt>
        <dd class="inline whitespace-pre-line text-text-secondary">
          {#each field.values as { value }, index (index)}
            {const url = $derived(key === "url" && typeof value === "string" ? URL.parse(value) : null)}
            {#if index}{", "}{/if}
            {#if url?.protocol === "https:" && !url.username && !url.password}
              <a
                class="text-accent hover:underline"
                href={url.href}
                rel="noopener noreferrer"
                target="_blank"
              >
                {url.href}<ExternalLink
                  size={12}
                  aria-hidden="true"
                  class="ml-1 inline align-middle"
                />
              </a>
            {:else}
              {value}
            {/if}
          {/each}
        </dd>
      </div>
    {/each}
  </dl>
{/if}

<script lang="ts">
import BookOpen from "@lucide/svelte/icons/book-open";
import Ellipsis from "@lucide/svelte/icons/ellipsis";
import GitMerge from "@lucide/svelte/icons/git-merge";
import { DropdownMenu, IconButton } from "@trakkin/svelte";

type Props = { itemUrl?: string; mappingUrl?: string; title: string };

let { itemUrl, mappingUrl, title }: Props = $props();

const links = $derived([
  ...(itemUrl ? [{ href: itemUrl, label: "Open item", icon: BookOpen }] : []),
  ...(mappingUrl ? [{ href: mappingUrl, label: "Find mappings", icon: GitMerge }] : []),
]);
</script>

{#if links.length === 1}
  {const link = $derived(links[0])}
  <IconButton
    size="sm"
    href={link.href}
    label={link.label}
  >
    <link.icon
      size={14}
      aria-hidden="true"
    />
  </IconButton>
{:else if links.length}
  <DropdownMenu.Root>
    <DropdownMenu.Trigger>
      {#snippet child({ props })}
        <IconButton
          {...props}
          size="sm"
          label={`Actions for ${title}`}
          title="Item actions"
        >
          <Ellipsis
            size={16}
            aria-hidden="true"
          />
        </IconButton>
      {/snippet}
    </DropdownMenu.Trigger>
    <DropdownMenu.Content align="end">
      {#each links as link (link.href)}
        <DropdownMenu.Item>
          {#snippet child({ props })}
            <a
              {...props}
              href={link.href}
            >
              <link.icon
                size={14}
                aria-hidden="true"
              />
              {link.label}
            </a>
          {/snippet}
        </DropdownMenu.Item>
      {/each}
    </DropdownMenu.Content>
  </DropdownMenu.Root>
{/if}

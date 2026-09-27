<script lang="ts">
import { BookOpen, Ellipsis, GitMerge } from "@lucide/svelte";
import { DropdownMenu, IconButton } from "@trakkin/svelte";

type Props = { libraryUrl?: string; mappingUrl?: string; title: string };

let { libraryUrl, mappingUrl, title }: Props = $props();
const links = $derived([
  ...(libraryUrl ? [{ href: libraryUrl, label: "Open library", icon: BookOpen }] : []),
  ...(mappingUrl ? [{ href: mappingUrl, label: "Find mappings", icon: GitMerge }] : []),
]);
</script>

{#if links.length === 1}
  {@const link = links[0]}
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

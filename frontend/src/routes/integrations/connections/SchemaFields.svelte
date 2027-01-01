<script lang="ts">
import { Field, Select, TextInput } from "@trakkin/svelte";
import type { ConfigurationField } from "#/lib/api/generated/client.ts";
import { type FieldDrafts, fieldItems, fieldValue } from "#/routes/integrations/connections/fields.ts";

type Props = {
  fields: ConfigurationField[];
  drafts: FieldDrafts;
  missing?: string[];
  savedSecrets?: string[];
  onupdate: (key: string, value: string) => void;
};

let { fields, drafts, missing = [], savedSecrets, onupdate }: Props = $props();
</script>

{#if fields.length > 0}
  <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
    {#each fields as field (field.key)}
      {const saved = $derived(field.secret && savedSecrets?.includes(field.key))}
      {const items = $derived(fieldItems(field))}
      <Field
        label={field.valueKind === "bytes" && !field.optionsOnly && items.length === 0
          ? `${field.displayName} (hexadecimal)`
          : field.displayName}
        description={saved ? "Secret saved" : undefined}
        required={field.required}
      >
        {#snippet children(hint)}
          {#if field.optionsOnly || items.length > 0}
            <Select
              disabled={items.length <= 1}
              ariaInvalid={missing.includes(field.key)}
              ariaLabel={field.displayName}
              {items}
              onValueChange={(value) => onupdate(field.key, value)}
              placeholder={field.placeholder || `Select ${field.displayName}`}
              triggerClass="w-full min-w-0"
              value={fieldValue(field, drafts, savedSecrets !== undefined)}
            />
          {:else}
            <TextInput
              aria-describedby={hint}
              aria-invalid={missing.includes(field.key)}
              aria-label={field.displayName}
              autocomplete={field.secret ? "off" : undefined}
              class="w-full"
              inputmode={field.valueKind === "decimal" ? "decimal" : undefined}
              oninput={(event) => onupdate(field.key, event.currentTarget.value)}
              placeholder={saved ? "Enter replacement" : field.placeholder || undefined}
              required={field.required}
              type={field.secret ? "password" : "text"}
              value={fieldValue(field, drafts, savedSecrets !== undefined)}
            />
          {/if}
        {/snippet}
      </Field>
    {/each}
  </div>
{/if}

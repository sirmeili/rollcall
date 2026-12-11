<script lang="ts">
  /** A product's editable values in its expanded row, for Editors: one input per value, each
   * with a short hint, one under another on a phone and side by side over phone width. Each
   * saves its row when it is left. */
  import type { Product } from "#lib/api/types.ts";
  import { hexText } from "#lib/format.ts";
  import {
    NAME_FIELD,
    NUMBER_FIELD_KEYS,
    NUMBER_FIELDS,
    PRICE_FIELD,
    priceLabel,
  } from "#lib/product-fields.ts";
  import { fieldHandlers, type RowEditing, statusText } from "#lib/product-saves.svelte.ts";
  import { type Draft, draftFault, productRowId } from "#lib/products.ts";

  interface Props {
    product: Product;
    draft: Draft;
    editing: RowEditing;
  }

  let { product, draft, editing }: Props = $props();
  const fault = $derived(draftFault(draft));
  const status = $derived(editing.status(product.id));
  const failing = $derived(fault !== null || status?.kind === "failed");
  const id = $derived(productRowId(product.id));
</script>

<div class="fields">
  <div class="field name">
    <label for="{id}-name">{NAME_FIELD.label}</label>
    <input
      id="{id}-name"
      class="title"
      type="text"
      maxlength={NAME_FIELD.maxlength}
      aria-label="{NAME_FIELD.label} for #{hexText(product.color_rgba)}"
      aria-describedby="{id}-name-hint"
      aria-invalid={fault?.field === "display_name"}
      bind:value={draft.display_name}
      {...fieldHandlers(editing, product.id, "display_name")}
    />
    <p class="hint muted" id="{id}-name-hint">{NAME_FIELD.hint}</p>
  </div>
  {#each NUMBER_FIELD_KEYS as key (key)}
    {@const info = NUMBER_FIELDS[key]}
    <div class="field">
      <label for="{id}-{key}">{info.label}</label>
      <input
        id="{id}-{key}"
        type="number"
        inputmode="numeric"
        {...info.limits}
        aria-label="{info.label} for {product.display_name}"
        aria-describedby="{id}-{key}-hint"
        aria-invalid={fault?.field === key}
        bind:value={draft[key]}
        {...fieldHandlers(editing, product.id, key)}
      />
      <p class="hint muted" id="{id}-{key}-hint">{info.hint}</p>
    </div>
  {/each}
  <div class="field">
    <label for="{id}-price">{priceLabel()}</label>
    <input
      id="{id}-price"
      type="text"
      inputmode="decimal"
      autocomplete="off"
      placeholder="none"
      aria-label="{priceLabel()} for {product.display_name}"
      aria-describedby="{id}-price-hint"
      aria-invalid={fault?.field === "default_price"}
      bind:value={draft.default_price}
      {...fieldHandlers(editing, product.id, "default_price")}
    />
    <p class="hint muted" id="{id}-price-hint">{PRICE_FIELD.hint}</p>
  </div>
  <p role="status" class="rowstatus" class:error={failing} class:muted={!failing}>
    {statusText(fault?.text ?? null, status)}
  </p>
</div>

<style>
  .fields {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  label {
    font-size: 12px;
    font-weight: 600;
    color: var(--muted);
    text-transform: uppercase;
    letter-spacing: 0.05em;
  }

  input {
    width: 100%;
    box-sizing: border-box;
  }

  input:not(.title) {
    font-family: var(--font-mono);
  }

  .title {
    font-family: var(--font-head);
    font-weight: 600;
  }

  .hint {
    margin: 0;
    font-size: 12px;
  }

  .rowstatus {
    margin: 0;
    font-size: 13px;
    min-height: 1lh;
  }

  /* Over phone width the fields sit side by side in columns, the name across two, and wrap
     when they don't fit; the status line stays on a line of its own under them. */
  @media (min-width: 601px) {
    .fields {
      display: grid;
      grid-template-columns: repeat(auto-fit, minmax(130px, 1fr));
      gap: 12px 14px;
    }

    .field {
      min-width: 0;
    }

    .field.name {
      grid-column: span 2;
    }

    .rowstatus {
      grid-column: 1 / -1;
    }
  }
</style>

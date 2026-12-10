<script lang="ts">
  /** A product's values in its expanded row on a phone: what the Products table shows in its
   * columns, one per line. Editors get the table's inputs and open the Catalog color dialog
   * from its catalog color; Viewers see the values read-only. */
  import type { ProductSummary } from "#lib/api/types.ts";
  import type { CatalogEntry } from "#lib/catalog-links.ts";
  import CatalogColorCell from "#lib/components/products/CatalogColorCell.svelte";
  import ProductFields from "#lib/components/products/ProductFields.svelte";
  import {
    NAME_FIELD,
    NUMBER_FIELD_KEYS,
    NUMBER_FIELDS,
    numberText,
    priceLabel,
    priceText,
  } from "#lib/product-fields.ts";
  import type { RowEditing } from "#lib/product-saves.svelte.ts";
  import { type Draft, onOrderCell, sourceText } from "#lib/products.ts";

  interface Props {
    item: ProductSummary;
    /** The product's editable values; absent for Viewers. */
    draft?: Draft;
    /** Catalog colors by UUID, for a staged catalog color. */
    entries?: Map<string, CatalogEntry>;
    /** Opens the Catalog color dialog; absent for Viewers. */
    onopen?: (opener: HTMLElement) => void;
    /** Saving the product's fields; absent for Viewers. */
    editing?: RowEditing;
  }

  let { item, draft, entries = new Map(), onopen, editing }: Props = $props();
  const product = $derived(item.product);
</script>

{#if draft && editing}
  <ProductFields {product} {draft} {editing} />
{/if}
<dl>
  {#if !(draft && editing)}
    <dt>{NAME_FIELD.label}</dt>
    <dd class="name">{product.display_name}</dd>
    {#each NUMBER_FIELD_KEYS as key (key)}
      <dt>{NUMBER_FIELDS[key].label}</dt>
      <dd class="mono">{numberText(product, key)}</dd>
    {/each}
    <dt>{priceLabel()}</dt>
    <dd class={product.default_price_minor === null ? "muted" : "mono"}>{priceText(product)}</dd>
  {/if}
  <dt>On order</dt>
  <dd class="mono" class:muted={item.on_order === 0}>{onOrderCell(item)}</dd>
  <dt>Source</dt>
  <dd>{sourceText(product)}</dd>
  <dt>Catalog color</dt>
  <dd>
    <CatalogColorCell
      productName={product.display_name}
      link={product.catalog_link}
      staged={draft?.catalog_color}
      stagedEntry={draft?.catalog_color ? entries.get(draft.catalog_color) : undefined}
      {onopen}
    />
  </dd>
</dl>

<style>
  dl {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    gap: 6px 14px;
    margin: 0;
    font-size: 14px;
    align-items: center;
  }

  dt {
    font-size: 12px;
    font-weight: 600;
    color: var(--muted);
    text-transform: uppercase;
    letter-spacing: 0.05em;
  }

  dd {
    margin: 0;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .name {
    font-family: var(--font-head);
    font-weight: 600;
  }
</style>

<script lang="ts">
  /** A product's values in its expanded row, one per line on a phone; over phone width the
   * five editable ones sit side by side. Editors get inputs and open the Catalog color dialog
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
<div class="values">
  {#if !(draft && editing)}
    <dl class="fields">
      <div class="field name">
        <dt>{NAME_FIELD.label}</dt>
        <dd>{product.display_name}</dd>
      </div>
      {#each NUMBER_FIELD_KEYS as key (key)}
        <div class="field">
          <dt>{NUMBER_FIELDS[key].label}</dt>
          <dd class="mono">{numberText(product, key)}</dd>
        </div>
      {/each}
      <div class="field">
        <dt>{priceLabel()}</dt>
        <dd class={product.default_price_minor === null ? "muted" : "mono"}>
          {priceText(product)}
        </dd>
      </div>
    </dl>
  {/if}
  <dl>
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
</div>

<style>
  /* On a phone the values are one grid of terms and values, one per line. */
  .values {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    gap: 6px 14px;
    font-size: 14px;
  }

  dl {
    grid-column: 1 / -1;
    display: grid;
    grid-template-columns: subgrid;
    row-gap: 6px;
    margin: 0;
    align-items: center;
  }

  .field {
    display: contents;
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

  .name dd {
    font-family: var(--font-head);
    font-weight: 600;
  }

  /* Over phone width a Viewer's five values sit side by side, in the columns of an
     Editor's fields, the name across two, and wrap when they don't fit. */
  @media (min-width: 601px) {
    .values {
      display: flex;
      flex-direction: column;
      gap: 14px;
    }

    dl {
      grid-template-columns: auto minmax(0, 1fr);
      column-gap: 14px;
    }

    .fields {
      grid-template-columns: repeat(auto-fit, minmax(130px, 1fr));
      gap: 12px 14px;
      align-items: start;
    }

    .field {
      display: flex;
      flex-direction: column;
      gap: 4px;
      min-width: 0;
    }

    .field.name {
      grid-column: span 2;
    }
  }
</style>

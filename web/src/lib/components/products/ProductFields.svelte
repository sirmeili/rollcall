<script lang="ts">
  /** A product's editable values in its expanded row on a phone, for Editors: the inputs of
   * the Products table's row, one under another, each with a short hint. Each saves its row
   * when it is left, as in the table. */
  import type { Product } from "#lib/api/types.ts";
  import { hexText } from "#lib/format.ts";
  import { currencySymbol } from "#lib/money.ts";
  import { fieldHandlers, type RowEditing, statusText } from "#lib/product-saves.svelte.ts";
  import { type Draft, draftFault } from "#lib/products.ts";

  interface Props {
    product: Product;
    draft: Draft;
    editing: RowEditing;
  }

  let { product, draft, editing }: Props = $props();
  const fault = $derived(draftFault(draft));
  const status = $derived(editing.status(product.id));
  const failing = $derived(fault !== null || status?.kind === "failed");
  const id = $derived(`product-${product.id}`);
</script>

<div class="fields">
  <div class="field">
    <label for="{id}-name">Display name</label>
    <input
      id="{id}-name"
      class="title"
      type="text"
      maxlength="100"
      aria-label="Display name for #{hexText(product.color_rgba)}"
      aria-describedby="{id}-name-hint"
      aria-invalid={fault?.field === "display_name"}
      bind:value={draft.display_name}
      {...fieldHandlers(editing, product.id, "display_name")}
    />
    <p class="hint muted" id="{id}-name-hint">Up to 100 characters.</p>
  </div>
  <div class="field">
    <label for="{id}-low">Low at ≤ (sealed)</label>
    <input
      id="{id}-low"
      type="number"
      inputmode="numeric"
      min="0"
      max="1000"
      step="1"
      aria-label="Low-stock threshold for {product.display_name}"
      aria-describedby="{id}-low-hint"
      aria-invalid={fault?.field === "low_stock_threshold"}
      bind:value={draft.low_stock_threshold}
      {...fieldHandlers(editing, product.id, "low_stock_threshold")}
    />
    <p class="hint muted" id="{id}-low-hint">Sealed spools. 0 turns the low-stock alert off.</p>
  </div>
  <div class="field">
    <label for="{id}-nearly">Nearly out at ≤ (%)</label>
    <input
      id="{id}-nearly"
      type="number"
      inputmode="numeric"
      min="0"
      max="100"
      step="1"
      aria-label="Nearly-out % for {product.display_name}"
      aria-describedby="{id}-nearly-hint"
      aria-invalid={fault?.field === "nearly_out_pct"}
      bind:value={draft.nearly_out_pct}
      {...fieldHandlers(editing, product.id, "nearly_out_pct")}
    />
    <p class="hint muted" id="{id}-nearly-hint">
      An open spool at or below this AMS % is marked nearly out.
    </p>
  </div>
  <div class="field">
    <label for="{id}-almost">Almost gone at ≤ (%)</label>
    <input
      id="{id}-almost"
      type="number"
      inputmode="numeric"
      min="0"
      max="100"
      step="1"
      aria-label="Almost-gone % for {product.display_name}"
      aria-describedby="{id}-almost-hint"
      aria-invalid={fault?.field === "almost_gone_pct"}
      bind:value={draft.almost_gone_pct}
      {...fieldHandlers(editing, product.id, "almost_gone_pct")}
    />
    <p class="hint muted" id="{id}-almost-hint">
      A lower AMS %, for when a spool is about to run out. 0 turns it off.
    </p>
  </div>
  <div class="field">
    <label for="{id}-price">Default price ({currencySymbol()})</label>
    <input
      id="{id}-price"
      type="text"
      inputmode="decimal"
      autocomplete="off"
      placeholder="none"
      aria-label="Default price ({currencySymbol()}) for {product.display_name}"
      aria-describedby="{id}-price-hint"
      aria-invalid={fault?.field === "default_price"}
      bind:value={draft.default_price}
      {...fieldHandlers(editing, product.id, "default_price")}
    />
    <p class="hint muted" id="{id}-price-hint">
      What a spool of it costs, for its spools without a price of their own. Empty for none.
    </p>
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
</style>

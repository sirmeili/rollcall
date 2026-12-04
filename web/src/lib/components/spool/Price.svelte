<script lang="ts">
  import { describeError } from "#lib/api/errors.ts";
  import type { SpoolChanges } from "#lib/api/stock.ts";
  import type { SpoolDetail } from "#lib/api/types.ts";
  import { currencySymbol, formatPrice, parsePrice, priceInput } from "#lib/money.ts";

  /** The spool's price in effect: its own spool price, else its product's default price.
   * Editors and Admins set or clear its own price in place, with no history (ADR-0019). */
  interface Props {
    spool: SpoolDetail;
    canEdit: boolean;
    onsave: (changes: SpoolChanges) => Promise<void>;
  }

  let { spool, canEdit, onsave }: Props = $props();

  // The edited copy, reset when another spool (or a saved one) is shown.
  let typed = $state("");
  let busy = $state(false);
  let message = $state<string | null>(null);

  $effect.pre(() => {
    typed = priceInput(spool.spool_price_minor);
  });

  const parsed = $derived(parsePrice(typed));
  const invalid = $derived(parsed === undefined);
  const dirty = $derived(!invalid && parsed !== spool.spool_price_minor);
  const defaultPrice = $derived(spool.product.default_price_minor);
  const label = $derived(`Spool price (${currencySymbol()})`);
  const sourceText = $derived(
    spool.price_source === "spool" ? "This spool's own price" : "The product's default price",
  );

  async function send(price: number | null): Promise<void> {
    busy = true;
    message = null;
    try {
      await onsave({ spool_price_minor: price });
      message = "Saved price";
    } catch (error) {
      message = describeError(error);
    } finally {
      busy = false;
    }
  }

  function save(event: SubmitEvent): void {
    event.preventDefault();
    if (dirty) void send(parsed ?? null);
  }
</script>

<section class="card" aria-labelledby="price-h">
  <h2 id="price-h" class="label">Price</h2>
  <dl>
    <dt>Price</dt>
    {#if spool.price_minor === null}
      <dd class="muted">No price</dd>
    {:else}
      <dd>
        <span class="amount">{formatPrice(spool.price_minor)}</span>
        <span class="muted source">{sourceText}</span>
      </dd>
    {/if}
  </dl>
  {#if canEdit}
    <form novalidate onsubmit={save}>
      <label>
        {label}
        <input
          type="text"
          inputmode="decimal"
          autocomplete="off"
          placeholder={defaultPrice === null ? "none" : `${priceInput(defaultPrice)} (default)`}
          aria-invalid={invalid ? "true" : undefined}
          bind:value={typed}
        />
        {#if invalid}<span class="problem">Enter an amount like 24.99.</span>{/if}
      </label>
      <p class="muted">Empty: the spool takes its product's default price.</p>
      <div class="row">
        <button type="submit" disabled={busy || !dirty}>Save price</button>
        {#if spool.spool_price_minor !== null}
          <button type="button" disabled={busy} onclick={() => send(null)}
            >Use the default price</button
          >
        {/if}
        {#if message}<span role="status" class="muted">{message}</span>{/if}
      </div>
    </form>
  {/if}
</section>

<style>
  form,
  dl {
    display: flex;
    flex-direction: column;
    gap: 12px;
    margin: 0;
  }

  form {
    margin-top: 12px;
  }

  label,
  dt {
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 13px;
    font-weight: 600;
    color: var(--muted);
  }

  dd {
    margin: -8px 0 0;
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 8px;
  }

  .amount {
    font-family: var(--font-mono);
    font-weight: 700;
  }

  .source {
    font-size: 13px;
  }

  input {
    font-family: var(--font-mono);
  }

  p {
    margin: 0;
    font-size: 13px;
  }

  .problem {
    color: var(--danger);
    font-weight: 400;
  }

  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 12px;
  }
</style>

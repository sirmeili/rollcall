<script lang="ts">
  import { currencySymbol, formatPrice, parsePrice, priceInput } from "#lib/money.ts";
  import { restQuestion, type PricePrompt } from "#lib/phone/delivery.svelte.ts";

  /** The price step of a New scan in Delivery: the spool's price (filled in with the
   * product's default price, and skippable), then whether the rest of the delivery's spools
   * of its filament line take it. */
  interface Props {
    prompt: PricePrompt;
    onenter: (price: number) => void;
    onskip: () => void;
    onrest: (yes: boolean) => void;
  }

  let { prompt, onenter, onskip, onrest }: Props = $props();

  let typed = $state("");
  let entered = $state<number | null>(null);

  // A new prompt starts from its default price.
  $effect.pre(() => {
    typed = priceInput(prompt.fill);
  });

  const parsed = $derived(parsePrice(typed));
  const invalid = $derived(parsed === undefined);
  const label = $derived(`Price (${currencySymbol()})`);

  function save(event: SubmitEvent): void {
    event.preventDefault();
    if (parsed === undefined) return;
    if (parsed === null) {
      onskip();
      return;
    }
    entered = parsed;
    onenter(parsed);
  }
</script>

{#if prompt.step === "price"}
  <form class="price" novalidate onsubmit={save} aria-label="Spool price">
    <label>
      {label}{prompt.line ? ` · ${prompt.line}` : ""}
      <!-- svelte-ignore a11y_autofocus -->
      <input
        type="text"
        inputmode="decimal"
        autocomplete="off"
        autofocus
        placeholder="none"
        aria-invalid={invalid ? "true" : undefined}
        bind:value={typed}
      />
      {#if invalid}<span class="problem">Enter an amount like 24.99.</span>{/if}
    </label>
    <div class="row">
      <button type="button" onclick={onskip}>Skip</button>
      <button type="submit" class="primary" disabled={invalid}>Save price</button>
    </div>
  </form>
{:else if prompt.line}
  <div class="price" role="group" aria-label="Price for the rest">
    <p>
      {restQuestion(prompt.line)}
      {#if entered !== null}<span class="muted">({formatPrice(entered)})</span>{/if}
    </p>
    <div class="row">
      <button type="button" onclick={() => onrest(false)}>No, ask each time</button>
      <button type="button" class="primary" onclick={() => onrest(true)}>Yes</button>
    </div>
  </div>
{/if}

<style>
  .price {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  label {
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 13px;
    font-weight: 600;
    color: var(--muted);
  }

  input {
    font-size: 18px;
    min-height: 48px;
  }

  p {
    margin: 0;
    font-size: 16px;
    font-weight: 600;
  }

  .problem {
    color: var(--lowtext);
    font-weight: 500;
  }

  .row {
    display: flex;
    gap: 10px;
  }

  .row button {
    flex: 1;
    min-height: 52px;
    border-radius: 14px;
    font-size: 16px;
  }
</style>

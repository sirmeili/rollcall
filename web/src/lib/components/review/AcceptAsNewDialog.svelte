<script lang="ts">
  /** Accept as new: the spool the AMS saw first went in full. Takes an optional spool price,
   * filled in with the product's default price once it loads. Cancel, Escape or the dimmed
   * page close it without accepting. */
  import { keepTabInside } from "#lib/focus-trap.ts";
  import { currencySymbol, parsePrice, priceInput } from "#lib/money.ts";
  import { backCloses } from "#lib/phone/back-layer.svelte.ts";

  interface Props {
    /** The spool, such as "Black PLA Basic #11". */
    name: string;
    /** The product's default price; undefined while it loads. */
    defaultPrice: number | null | undefined;
    busy: boolean;
    failure: string | null;
    onconfirm: (spoolPriceMinor: number | null) => void;
    onclose: () => void;
  }

  let { name, defaultPrice, busy, failure, onconfirm, onclose }: Props = $props();

  backCloses(() => onclose());

  let typed = $state("");
  let edited = $state(false);

  // Fill in the default price when it arrives, unless something was typed already.
  $effect.pre(() => {
    if (!edited && defaultPrice !== undefined) typed = priceInput(defaultPrice);
  });

  const parsed = $derived(parsePrice(typed));
  const invalid = $derived(parsed === undefined);

  let box: HTMLDivElement;

  $effect(() => {
    box.querySelector<HTMLElement>("input")?.focus();
  });

  function keydown(event: KeyboardEvent): void {
    if (event.key === "Escape") {
      event.preventDefault();
      onclose();
      return;
    }
    keepTabInside(box, event);
  }

  function submit(event: SubmitEvent): void {
    event.preventDefault();
    if (!invalid) onconfirm(parsed ?? null);
  }
</script>

<button type="button" class="dim" aria-label="Cancel" tabindex="-1" onclick={onclose}></button>
<div
  class="asnewdlg"
  role="dialog"
  aria-modal="true"
  aria-labelledby="asnew-title"
  tabindex="-1"
  bind:this={box}
  onkeydown={keydown}
>
  <form novalidate onsubmit={submit}>
    <div class="top"><h2 id="asnew-title">Accept as new</h2></div>
    <div class="body">
      <p>
        {name} was full when it went into the AMS. RollCall records it Received just before the AMS saw
        it, and it counts as arrived.
      </p>
      <label>
        Spool price ({currencySymbol()})
        <input
          type="text"
          inputmode="decimal"
          autocomplete="off"
          placeholder="none"
          aria-invalid={invalid ? "true" : undefined}
          bind:value={typed}
          oninput={() => (edited = true)}
        />
        {#if invalid}<span class="problem">Enter an amount like 24.99.</span>{/if}
      </label>
      <p class="hint">Optional. Filled in with the product's default price.</p>
      {#if failure}<p role="alert" class="error">{failure}</p>{/if}
    </div>
    <div class="foot">
      <button type="button" onclick={onclose}>Cancel</button>
      <button type="submit" class="primary" disabled={busy || invalid}>Accept as new</button>
    </div>
  </form>
</div>

<style>
  .dim {
    position: fixed;
    inset: 0;
    z-index: 40;
    border: 0;
    border-radius: 0;
    background: rgba(28, 27, 25, 0.45);
  }

  .asnewdlg {
    position: fixed;
    z-index: 41;
    top: 50%;
    left: 50%;
    transform: translate(-50%, -50%);
    width: min(460px, calc(100vw - 32px));
    max-height: calc(100vh - 64px);
    overflow: auto;
    border: 1px solid var(--line);
    border-radius: 16px;
    background: var(--surface);
    color: var(--text);
    box-shadow: 0 20px 60px rgba(0, 0, 0, 0.3);
  }

  .top {
    padding: 20px 22px 14px;
    border-bottom: 1px solid var(--line);
  }

  h2 {
    margin: 0;
    font-family: var(--font-head);
    font-size: 22px;
  }

  .body {
    padding: 16px 22px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  p {
    margin: 0;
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
    font-family: var(--font-mono);
  }

  .problem {
    color: var(--danger);
    font-weight: 400;
  }

  .hint {
    font-size: 13px;
    color: var(--muted);
  }

  .foot {
    display: flex;
    justify-content: flex-end;
    gap: 10px;
    padding: 14px 22px 18px;
    border-top: 1px solid var(--line);
  }
</style>

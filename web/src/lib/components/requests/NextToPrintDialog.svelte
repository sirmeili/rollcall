<script lang="ts">
  /** "Next to print on …": choose one of `options` (the printers, from a request; the
   * requests, from the Printer page) and the job count, then mark. Each option says what it
   * would change, such as the request it replaces. Cancel, Escape or the dimmed page close
   * it without marking. With no job count, it only chooses: linking a print job (#355). */
  import { untrack } from "svelte";
  import { keepTabInside } from "#lib/focus-trap.ts";
  import { backCloses } from "#lib/phone/back-layer.svelte.ts";
  import { JOB_COUNT_MAX } from "#lib/requests/labels.ts";

  export interface Option {
    id: number;
    name: string;
    /** What choosing it means, such as "Replaces #41 Hinge plate". */
    note: string;
    /** The note warns: choosing it replaces another request's mark. */
    replaces?: boolean;
  }

  interface Props {
    title: string;
    legend: string;
    options: Option[];
    /** Chosen at first. */
    chosen?: number | null;
    /** Null: no job count is asked for. */
    jobCount: number | null;
    /** The fewest the job count may be: one more than already printed. */
    minCount?: number;
    /** The confirm button's words, and what the choice does. */
    confirmLabel?: string;
    hint?: string;
    busy: boolean;
    failure: string | null;
    onconfirm: (id: number, jobCount: number) => void;
    onclose: () => void;
  }

  let {
    title,
    legend,
    options,
    chosen = null,
    jobCount,
    minCount = 1,
    confirmLabel = "Mark next to print",
    hint = "The next print job that starts on this printer is this request's, and so are its retries. A printer has one request next to print.",
    busy,
    failure,
    onconfirm,
    onclose,
  }: Props = $props();

  backCloses(() => onclose());

  // Started from what was chosen when it opened.
  let picked = $state<number | null>(untrack(() => chosen ?? options[0]?.id ?? null));
  const counted = untrack(() => jobCount !== null);
  let count = $state<number | null>(untrack(() => jobCount));
  const valid = $derived(
    picked !== null &&
      (!counted ||
        (count !== null && Number.isInteger(count) && count >= minCount && count <= JOB_COUNT_MAX)),
  );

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
    if (picked !== null && valid) onconfirm(picked, count ?? 1);
  }
</script>

<button type="button" class="dim" aria-label="Cancel" tabindex="-1" onclick={onclose}></button>
<div
  class="ntpdlg"
  role="dialog"
  aria-modal="true"
  aria-labelledby="ntp-title"
  tabindex="-1"
  bind:this={box}
  onkeydown={keydown}
>
  <form onsubmit={submit}>
    <div class="top"><h2 id="ntp-title">{title}</h2></div>
    <div class="body">
      {#if options.length}
        <fieldset>
          <legend>{legend}</legend>
          {#each options as option (option.id)}
            <label class="pick">
              <input type="radio" name="ntp-option" value={option.id} bind:group={picked} />
              <span>{option.name}<small class:replaces={option.replaces}>{option.note}</small></span
              >
            </label>
          {/each}
        </fieldset>
      {:else}
        <p class="hint">Nothing to choose from.</p>
      {/if}
      {#if counted}
        <label class="count"
          >Job count
          <input
            type="number"
            min={minCount}
            max={JOB_COUNT_MAX}
            step="1"
            required
            bind:value={count}
          /></label
        >
      {/if}
      <p class="hint">{hint}</p>
      {#if failure}<p role="alert" class="error">{failure}</p>{/if}
    </div>
    <div class="foot">
      <button type="button" onclick={onclose}>Cancel</button>
      <button type="submit" class="primary" disabled={busy || !valid}>{confirmLabel}</button>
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

  .ntpdlg {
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

  fieldset {
    border: 0;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  legend {
    padding: 0;
    margin: 0 0 6px;
    font-weight: 600;
    font-size: 14px;
  }

  .pick {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 10px 12px;
    border: 1px solid var(--line);
    border-radius: 10px;
    min-height: 44px;
  }

  .pick input {
    margin-top: 3px;
  }

  .pick span {
    display: flex;
    flex-direction: column;
    gap: 2px;
    font-weight: 600;
  }

  .pick small {
    font-size: 13px;
    font-weight: 400;
    color: var(--muted);
  }

  .pick small.replaces {
    color: var(--lowtext);
  }

  .count {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 13px;
    color: var(--muted);
  }

  .count input {
    width: 90px;
  }

  .hint {
    margin: 0;
    font-size: 13px;
    color: var(--muted);
  }

  .error {
    margin: 0;
  }

  .foot {
    display: flex;
    justify-content: flex-end;
    gap: 10px;
    padding: 14px 22px 18px;
    border-top: 1px solid var(--line);
  }
</style>

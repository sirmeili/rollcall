<script lang="ts">
  /** A request's Printing card, for Editors and Admins: the printers it is Next to print on,
   * "Next to print on …" while it can be marked, and its job count, which can be raised or
   * lowered to more than the jobs already printed. A refused change says why. */
  import { listCurrentJobs, type PrinterNow } from "#lib/api/print-jobs.ts";
  import { describeError } from "#lib/api/errors.ts";
  import {
    markNextToPrint,
    type PrintRequest,
    problemsOf,
    setJobCount,
  } from "#lib/api/requests.ts";
  import NextToPrintDialog, {
    type Option,
  } from "#lib/components/requests/NextToPrintDialog.svelte";
  import { JOB_COUNT_MAX } from "#lib/requests/labels.ts";

  interface Props {
    request: PrintRequest;
    onchange: (request: PrintRequest) => void;
  }

  let { request, onchange }: Props = $props();

  const printed = $derived(request.progress?.finished ?? 0);
  let count = $state<number | null>(null);
  let busy = $state(false);
  let failure = $state<string | null>(null);
  let printers = $state<PrinterNow[] | null>(null);
  let dialogFailure = $state<string | null>(null);

  $effect(() => {
    count = request.job_count;
  });

  /** Each printer, and what marking it would change. */
  function options(found: PrinterNow[]): Option[] {
    return found.map((printer) => {
      const mine = request.next_to_print.some((m) => m.printer_id === printer.id);
      const other = printer.next_to_print;
      if (mine) return { id: printer.id, name: printer.name, note: "Already next to print here" };
      if (other && other.id !== request.id) {
        return {
          id: printer.id,
          name: printer.name,
          note: `Replaces #${other.id} ${other.title}`,
          replaces: true,
        };
      }
      return { id: printer.id, name: printer.name, note: "Nothing marked" };
    });
  }

  async function open(): Promise<void> {
    failure = null;
    dialogFailure = null;
    try {
      printers = await listCurrentJobs();
    } catch (error) {
      failure = describeError(error);
    }
  }

  function said(error: unknown): string {
    const problems = problemsOf(error);
    return problems ? Object.values(problems).join(" ") : describeError(error);
  }

  async function mark(printerId: number, jobCount: number): Promise<void> {
    busy = true;
    dialogFailure = null;
    try {
      onchange(await markNextToPrint(request.id, request.status, printerId, jobCount));
      printers = null;
    } catch (error) {
      dialogFailure = said(error);
    } finally {
      busy = false;
    }
  }

  async function change(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    if (count === null) return;
    busy = true;
    failure = null;
    try {
      onchange(await setJobCount(request.id, request.status, count));
    } catch (error) {
      failure = said(error);
    } finally {
      busy = false;
    }
  }
</script>

<section class="card sect" aria-labelledby="h-print">
  <h2 id="h-print">Printing</h2>
  <p class="label">Next to print on</p>
  {#if request.next_to_print.length}
    <ul class="marks">
      {#each request.next_to_print as mark (mark.printer_id)}<li>{mark.printer_name}</li>{/each}
    </ul>
  {:else}
    <p class="hint">Not marked on a printer.</p>
  {/if}
  {#if request.can_mark_next_to_print}
    <div>
      <button type="button" class="primary" disabled={busy} onclick={open}
        >Next to print on …</button
      >
    </div>
  {/if}
  {#if request.can_change_job_count}
    <form class="countrow" onsubmit={change}>
      <label
        >Job count
        <input
          type="number"
          min={printed + 1}
          max={JOB_COUNT_MAX}
          step="1"
          required
          bind:value={count}
        /></label
      >
      <button
        type="submit"
        class="small"
        disabled={busy || count === null || count === request.job_count}>Change</button
      >
    </form>
    <p class="hint">
      How many finished print jobs it needs before it is Done{#if printed}: more than the {printed}
        already printed{/if}.
    </p>
  {/if}
  {#if failure}<p role="alert" class="error">{failure}</p>{/if}
</section>

{#if printers}
  <NextToPrintDialog
    title="Next to print on …"
    legend="Printer"
    options={options(printers)}
    jobCount={request.job_count}
    minCount={printed + 1}
    {busy}
    failure={dialogFailure}
    onconfirm={mark}
    onclose={() => (printers = null)}
  />
{/if}

<style>
  .label {
    margin: 0;
  }

  .marks {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .marks li {
    display: inline-flex;
    align-items: center;
    padding: 4px 10px;
    border-radius: 8px;
    background: var(--chip);
    font-weight: 600;
    font-size: 14px;
  }

  .countrow {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    gap: 8px;
  }

  .countrow label {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 13px;
    color: var(--muted);
  }

  .countrow input {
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
</style>

<script lang="ts">
  /** The Printer page (Editors and Admins): what each printer is doing now and what it ran
   * recently. One printer is a single panel with its recent jobs below; several are a card
   * each (side by side on a desktop, stacked on a phone), then one Recent jobs list with a
   * printer column and filter. The page refreshes while open. */
  import { describeError } from "#lib/api/errors.ts";
  import {
    listCurrentJobs,
    listPrintJobs,
    type PrinterNow,
    type PrintJobOut,
  } from "#lib/api/print-jobs.ts";
  import PrinterNowCard from "#lib/components/printer/PrinterNowCard.svelte";
  import RecentJobs from "#lib/components/printer/RecentJobs.svelte";
  import { viewport } from "#lib/viewport.svelte.ts";

  /** How often the page asks again: the printer reports about once a second. */
  const REFRESH_MS = 5_000;

  let printers = $state<PrinterNow[] | null>(null);
  let jobs = $state<PrintJobOut[] | null>(null);
  let failure = $state<string | null>(null);
  // The printer filter, with several printers: a printer's ID, or every printer.
  let shown = $state<number | undefined>(undefined);

  const screen = viewport();
  const several = $derived((printers?.length ?? 0) > 1);

  async function load(): Promise<void> {
    const filter = shown;
    try {
      const [now, recent] = await Promise.all([listCurrentJobs(), listPrintJobs(filter)]);
      if (filter !== shown) return; // the filter changed while loading
      printers = now;
      jobs = recent;
      failure = null;
    } catch (error) {
      failure = describeError(error);
    }
  }

  function choose(printerId: number | undefined): void {
    shown = printerId;
    void load();
  }

  $effect(() => {
    void load();
    const timer = setInterval(() => void load(), REFRESH_MS);
    return () => clearInterval(timer);
  });
</script>

<svelte:head><title>Printer · RollCall</title></svelte:head>

<div class="page">
  <div class="pagehead">
    <div>
      <h1>Printer</h1>
      <p>What each printer is doing, and what it ran.</p>
    </div>
  </div>

  {#if failure}<p class="error" role="alert">{failure}</p>{/if}

  {#if printers}
    {#if printers.length === 0}
      <p class="muted">No printers yet. An Admin adds them on the Devices page.</p>
    {:else if several}
      <ul class="printers" aria-label="Printers">
        {#each printers as printer (printer.id)}
          <li><PrinterNowCard {printer} /></li>
        {/each}
      </ul>
    {:else}
      <PrinterNowCard printer={printers[0]} single />
    {/if}
  {/if}

  {#if jobs}
    <section class="recent" aria-labelledby="recent-jobs">
      <div class="rhead">
        <h2 id="recent-jobs">Recent jobs</h2>
        {#if several && printers}
          <div class="filter" role="group" aria-label="Printer">
            <button
              type="button"
              class="chip small"
              aria-pressed={shown === undefined}
              onclick={() => choose(undefined)}>All printers</button
            >
            {#each printers as printer (printer.id)}
              <button
                type="button"
                class="chip small"
                aria-pressed={shown === printer.id}
                onclick={() => choose(printer.id)}>{printer.name}</button
              >
            {/each}
          </div>
        {/if}
      </div>
      <RecentJobs {jobs} showPrinter={several} phone={screen.phone} />
    </section>
  {/if}
</div>

<style>
  .printers {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(340px, 1fr));
    gap: 16px;
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .printers > li {
    display: flex;
    flex-direction: column;
  }

  .printers > li > :global(*) {
    flex: 1;
  }

  /* Stacked on a phone. */
  @media (max-width: 600px) {
    .printers {
      grid-template-columns: 1fr;
      gap: 12px;
    }
  }

  .recent {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .rhead {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
  }

  h2 {
    margin: 0;
    font-size: 22px;
  }

  .filter {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
</style>

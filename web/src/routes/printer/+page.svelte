<script lang="ts">
  /** The Printer page (Editors and Admins): what each printer is doing now and what it ran
   * recently. One printer is a single panel with its recent jobs below; several are a card
   * each (side by side on a desktop, stacked on a phone), then one Recent print jobs list with a
   * printer column and filter. Each printer shows its Next to print request, and "Mark a
   * request" chooses one of the Queued requests for it. A current job that belongs to no
   * request can be linked to one, and Recent print jobs can be linked, unlinked and corrected
   * (#355). The page refreshes while open. */
  import { describeError } from "#lib/api/errors.ts";
  import {
    listCurrentJobs,
    listPrintJobs,
    type PrinterNow,
    type PrintJobOut,
  } from "#lib/api/print-jobs.ts";
  import { listRequests, markNextToPrint, problemsOf, type RequestRow } from "#lib/api/requests.ts";
  import PrinterNowCard from "#lib/components/printer/PrinterNowCard.svelte";
  import FixableRecentJobs from "#lib/components/printer/FixableRecentJobs.svelte";
  import LinkJobDialog, {
    type LinkableJob,
    linkableRequests,
  } from "#lib/components/printer/LinkJobDialog.svelte";
  import NextToPrintDialog, {
    type Option,
  } from "#lib/components/requests/NextToPrintDialog.svelte";
  import { progressText } from "#lib/requests/labels.ts";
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

  // Marking a request Next to print on a printer: the printer, and the requests that can be.
  let marking = $state<PrinterNow | null>(null);
  let markable = $state<RequestRow[]>([]);
  let markBusy = $state(false);
  let markFailure = $state<string | null>(null);

  /** The Queued requests, and those waiting on filament after a print job, in queue order;
   * each says whose mark it would take over. */
  function options(printer: PrinterNow, rows: RequestRow[]): Option[] {
    return rows.map((row) => {
      const here = printer.next_to_print?.id === row.id;
      const other = printer.next_to_print && !here ? printer.next_to_print : null;
      return {
        id: row.id,
        name: `#${row.id} ${row.title}`,
        note: here
          ? "Already next to print here"
          : other
            ? `Replaces #${other.id} ${other.title}`
            : (progressText(row.progress)?.printed ?? "Not started"),
        replaces: other !== null,
      };
    });
  }

  async function startMarking(printer: PrinterNow): Promise<void> {
    markFailure = null;
    try {
      const rows = await listRequests({
        tab: "active",
        statuses: ["queued", "waiting_on_filament"],
        mine: false,
      });
      markable = rows.filter((row) => row.status === "queued" || row.progress !== null);
      marking = printer;
    } catch (error) {
      failure = describeError(error);
    }
  }

  async function mark(printer: PrinterNow, requestId: number, jobCount: number): Promise<void> {
    const row = markable.find((found) => found.id === requestId);
    if (!row) return;
    markBusy = true;
    markFailure = null;
    try {
      await markNextToPrint(requestId, row.status, printer.id, jobCount);
      marking = null;
      await load();
    } catch (error) {
      const problems = problemsOf(error);
      markFailure = problems ? Object.values(problems).join(" ") : describeError(error);
    } finally {
      markBusy = false;
    }
  }

  // Linking a printer's current job, which belongs to no request: the job, and the requests
  // it can be linked to.
  let linking = $state<{ job: LinkableJob; requests: RequestRow[] } | null>(null);

  async function startLinking(job: LinkableJob): Promise<void> {
    try {
      linking = { job, requests: await linkableRequests() };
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
          <li><PrinterNowCard {printer} onmark={startMarking} onlink={startLinking} /></li>
        {/each}
      </ul>
    {:else}
      <PrinterNowCard printer={printers[0]} single onmark={startMarking} onlink={startLinking} />
    {/if}
  {/if}

  {#if linking}
    <LinkJobDialog
      job={linking.job}
      requests={linking.requests}
      onlinked={load}
      onclose={() => (linking = null)}
    />
  {/if}

  {#if marking}
    {@const printer = marking}
    <NextToPrintDialog
      title="Next to print on {printer.name}"
      legend="Request"
      options={options(printer, markable)}
      chosen={printer.next_to_print?.id ?? null}
      jobCount={1}
      busy={markBusy}
      failure={markFailure}
      onconfirm={(requestId, jobCount) => mark(printer, requestId, jobCount)}
      onclose={() => (marking = null)}
    />
  {/if}

  {#if jobs}
    <section class="recent" aria-labelledby="recent-jobs">
      <div class="rhead">
        <h2 id="recent-jobs">Recent print jobs</h2>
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
      <FixableRecentJobs {jobs} showPrinter={several} phone={screen.phone} onchanged={load} />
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

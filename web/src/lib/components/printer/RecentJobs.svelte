<script lang="ts">
  /** The Printer page's Recent print jobs, newest first: a table, or rows on a phone. With
   * several printers, each job names its printer (as it was, for a removed one). Each names
   * the request it belongs to, with its badge, and a corrected result says so. With `fixes`,
   * each job offers link or unlink, and result correction once it has ended (#355). Once a
   * job has ended, each spool it used shows its grams, which can be corrected (#356). A job
   * linked to no request shows its person, or Unassigned, which `fixes` can set (#378), or
   * the collection it was put in and its owner, whose use it is; with `fixes`, an ended job
   * linked to no request can be put in a collection, moved or taken out (#419). */
  import type { CorrectedResult, PrintJobOut } from "#lib/api/print-jobs.ts";
  import CollectJob from "#lib/components/printer/CollectJob.svelte";
  import JobFixes from "#lib/components/printer/JobFixes.svelte";
  import JobPerson from "#lib/components/printer/JobPerson.svelte";
  import JobUsage from "#lib/components/printer/JobUsage.svelte";
  import ProgressBadge from "#lib/components/requests/ProgressBadge.svelte";
  import Ring from "#lib/components/ui/Ring.svelte";
  import { dateTime } from "#lib/format.ts";
  import { resultClass, resultLabel } from "#lib/print-jobs.ts";
  import { slotName } from "#lib/printers.ts";

  /** What an Editor or Admin can do to a job. */
  export interface Fixes {
    busy: boolean;
    link: (job: PrintJobOut) => void;
    unlink: (job: PrintJobOut) => void;
    correct: (job: PrintJobOut, result: CorrectedResult) => void;
  }

  interface Props {
    jobs: PrintJobOut[];
    showPrinter: boolean;
    phone: boolean;
    fixes?: Fixes;
    /** After a job's grams were corrected, or its person set. */
    oncorrected?: () => void;
  }

  let { jobs, showPrinter, phone, fixes, oncorrected = () => {} }: Props = $props();
</script>

{#snippet result(job: PrintJobOut)}
  <span class="result {resultClass(job)}">{resultLabel(job)}</span>
  {#if job.result_corrected}<span class="muted corrected">Corrected</span>{/if}
{/snippet}

{#snippet linked(job: PrintJobOut)}
  {#if job.request}
    <span class="req"
      ><a href="/requests/{job.request.id}">#{job.request.id} {job.request.title}</a>
      <ProgressBadge progress={job.request.progress} /></span
    >
  {:else}
    <span class="muted">None</span>
  {/if}
{/snippet}

{#snippet person(job: PrintJobOut)}
  {#if job.request}
    <span class="muted">The requester</span>
  {:else if job.collection}
    <span class="collected"
      ><a href="/collections/{job.collection.id}">{job.collection.name}</a>
      <span class="muted">{job.collection.owner ?? "No owner: Unassigned"}</span></span
    >
  {:else}
    <JobPerson
      jobId={job.id}
      jobName={job.name ?? "Unnamed print job"}
      person={job.person}
      canSet={fixes !== undefined}
      onchanged={oncorrected}
    />
  {/if}
{/snippet}

{#snippet jobFixes(job: PrintJobOut)}
  {#if fixes}
    {@const found = fixes}
    <JobFixes
      result={job.result}
      busy={found.busy}
      onlink={job.request ? undefined : () => found.link(job)}
      onunlink={job.request ? () => found.unlink(job) : undefined}
      oncorrect={(to) => found.correct(job, to)}
    />
    {#if job.ended_at && !job.request}
      <CollectJob jobId={job.id} collection={job.collection} onchanged={oncorrected} />
    {/if}
  {/if}
{/snippet}

{#snippet slots(job: PrintJobOut)}
  {@const used = job.slots}
  {#if used.length === 0}
    <span class="muted">None</span>
  {:else}
    <span class="slots">
      {#each used as slot (`${slot.ams_index}-${slot.tray_index}`)}
        <span class="slot">
          {#if slot.color_rgba}<Ring rgba={slot.color_rgba} size="sm" />{/if}
          {#if slot.product_name}{slot.product_name}
            <span class="muted">({slotName(slot.ams_index, slot.tray_index)})</span
            >{:else}{slotName(slot.ams_index, slot.tray_index)}{/if}
          {#if job.ended_at && slot.usage}
            <JobUsage
              jobId={job.id}
              usage={slot.usage}
              spoolName={slot.product_name ?? slotName(slot.ams_index, slot.tray_index)}
              canCorrect={true}
              {oncorrected}
            />
          {/if}
        </span>
      {/each}
    </span>
  {/if}
{/snippet}

{#if jobs.length === 0}
  <p class="muted none">No print jobs yet.</p>
{:else if phone}
  <ul class="rows" aria-label="Recent print jobs">
    {#each jobs as job (job.id)}
      <li>
        <div class="top">
          <span class="title">{job.name ?? "Unnamed print job"}</span>
          <span>{@render result(job)}</span>
        </div>
        <span class="meta"
          >{#if showPrinter}{job.printer_name} ·
          {/if}<span class="mono">{dateTime(job.started_at)}</span></span
        >
        {@render slots(job)}
        {#if job.request}{@render linked(job)}{:else}{@render person(job)}{/if}
        {@render jobFixes(job)}
      </li>
    {/each}
  </ul>
{:else}
  <div class="tablebox">
    <table aria-label="Recent print jobs">
      <thead>
        <tr>
          <th>When</th>
          {#if showPrinter}<th>Printer</th>{/if}
          <th>Name</th>
          <th>Result</th>
          <th>Request</th>
          <th>Slots used</th>
          <th>Person</th>
          {#if fixes}<th><span class="sr-only">Fixes</span></th>{/if}
        </tr>
      </thead>
      <tbody>
        {#each jobs as job (job.id)}
          <tr>
            <td class="mono when">{dateTime(job.started_at)}</td>
            {#if showPrinter}<td>{job.printer_name}</td>{/if}
            <td>{job.name ?? "Unnamed print job"}</td>
            <td>{@render result(job)}</td>
            <td>{@render linked(job)}</td>
            <td>{@render slots(job)}</td>
            <td>{@render person(job)}</td>
            {#if fixes}<td>{@render jobFixes(job)}</td>{/if}
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
{/if}

<style>
  .none {
    margin: 0;
  }

  .when {
    font-size: 13px;
    white-space: nowrap;
  }

  .result {
    font-size: 12px;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    padding: 3px 8px;
    border-radius: 6px;
    white-space: nowrap;
  }

  .result.finished {
    background: var(--okbg);
    color: var(--oktext);
  }

  .result.failed {
    background: var(--lowbg);
    color: var(--danger);
  }

  .result.end_not_seen {
    border: 1px dashed var(--muted);
    color: var(--muted);
  }

  .result.running {
    background: var(--text);
    color: var(--bg);
  }

  .corrected {
    display: block;
    margin-top: 4px;
    font-size: 12px;
  }

  .collected {
    display: inline-flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 2px 8px;
    font-size: 13px;
  }

  .req {
    display: inline-flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    font-size: 13px;
  }

  .slots {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 12px;
  }

  .slot {
    display: inline-flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    font-size: 13px;
  }

  .rows {
    margin: 0;
    padding: 0;
    list-style: none;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 14px;
  }

  .rows > li {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 12px 14px;
  }

  .rows > li + li {
    border-top: 1px solid var(--line);
  }

  .top {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 10px;
  }

  .title {
    font-family: var(--font-head);
    font-weight: 600;
    font-size: 15px;
    overflow-wrap: anywhere;
  }

  .meta {
    font-size: 13px;
    color: var(--muted);
  }
</style>

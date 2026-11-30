<script lang="ts">
  /** A request's Print jobs section: its jobs per attempt and, for Editors and Admins (#355),
   * the fixes. Each of the current attempt's jobs can be unlinked and its result corrected
   * while the request is open; "Link a print job" chooses one of the recent jobs that belong
   * to no request, while it is Queued or Waiting on Filament. A refused fix says why. */
  import { describeError } from "#lib/api/errors.ts";
  import {
    correctPrintJob,
    type CorrectedResult,
    listPrintJobs,
    type PrintJobOut,
  } from "#lib/api/print-jobs.ts";
  import {
    getRequest,
    linkPrintJob,
    type PrintRequest,
    type RequestJob,
    unlinkPrintJob,
  } from "#lib/api/requests.ts";
  import JobFixes from "#lib/components/printer/JobFixes.svelte";
  import NextToPrintDialog, {
    type Option,
  } from "#lib/components/requests/NextToPrintDialog.svelte";
  import PrintJobsList from "#lib/components/requests/PrintJobsList.svelte";
  import { dateTime } from "#lib/format.ts";
  import { resultLabel } from "#lib/print-jobs.ts";

  interface Props {
    request: PrintRequest;
    onchange: (request: PrintRequest) => void;
  }

  let { request, onchange }: Props = $props();

  let busy = $state(false);
  let failure = $state<string | null>(null);
  // Linking: the recent jobs that belong to no request, while choosing.
  let linkable = $state<PrintJobOut[] | null>(null);
  let linkFailure = $state<string | null>(null);

  async function run(change: () => Promise<PrintRequest>): Promise<boolean> {
    busy = true;
    failure = null;
    try {
      onchange(await change());
      return true;
    } catch (error) {
      failure = describeError(error);
      return false;
    } finally {
      busy = false;
    }
  }

  function unlink(job: RequestJob): void {
    void run(() => unlinkPrintJob(request.id, request.status, job.id));
  }

  function correct(job: RequestJob, result: CorrectedResult): void {
    void run(async () => {
      await correctPrintJob(job.id, result);
      return getRequest(request.id);
    });
  }

  /** A job's grams were corrected (#356): read the request again. */
  function corrected(): void {
    void run(() => getRequest(request.id));
  }

  async function startLinking(): Promise<void> {
    failure = null;
    linkFailure = null;
    try {
      linkable = (await listPrintJobs()).filter((job) => job.request === null);
    } catch (error) {
      failure = describeError(error);
    }
  }

  function options(jobs: PrintJobOut[]): Option[] {
    return jobs.map((job) => ({
      id: job.id,
      name: job.name ?? "Unnamed print job",
      note: `${job.printer_name} · ${dateTime(job.started_at)} · ${resultLabel(job)}`,
    }));
  }

  async function link(jobId: number): Promise<void> {
    busy = true;
    linkFailure = null;
    try {
      onchange(await linkPrintJob(request.id, request.status, jobId));
      linkable = null;
    } catch (error) {
      linkFailure = describeError(error);
    } finally {
      busy = false;
    }
  }
</script>

<section class="card sect" aria-labelledby="h-jobs">
  <h2 id="h-jobs">Print jobs</h2>
  {#if request.can_fix_print_jobs}
    <PrintJobsList
      attempts={request.print_jobs}
      canCorrect={request.can_correct_usage}
      oncorrected={corrected}
    >
      {#snippet actions(job: RequestJob, attempt: number)}
        {#if attempt === request.attempt}
          <JobFixes
            result={job.result}
            {busy}
            onunlink={() => unlink(job)}
            oncorrect={(result) => correct(job, result)}
          />
        {/if}
      {/snippet}
    </PrintJobsList>
  {:else}
    <PrintJobsList
      attempts={request.print_jobs}
      canCorrect={request.can_correct_usage}
      oncorrected={corrected}
    />
  {/if}
  {#if request.can_link_print_job}
    <div>
      <button type="button" class="small" disabled={busy} onclick={startLinking}
        >Link a print job</button
      >
    </div>
  {/if}
  {#if failure}<p role="alert" class="error">{failure}</p>{/if}
</section>

{#if linkable}
  <NextToPrintDialog
    title="Link a print job"
    legend="Print job"
    options={options(linkable)}
    jobCount={null}
    confirmLabel="Link"
    hint="It counts as if it had been linked while it printed: a finished print job takes its share of the holds."
    {busy}
    failure={linkFailure}
    onconfirm={(jobId) => link(jobId)}
    onclose={() => (linkable = null)}
  />
{/if}

<style>
  .error {
    margin: 0;
  }
</style>

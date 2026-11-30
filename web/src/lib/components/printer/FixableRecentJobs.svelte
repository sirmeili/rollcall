<script lang="ts">
  /** Recent jobs with their fixes, for the Printer page (#355): link a job to one of the
   * Queued requests, or those waiting on filament; unlink it from its request; correct its
   * result once it has ended. Each fix asks the page to read its data again; a refused one
   * says why. */
  import { describeError } from "#lib/api/errors.ts";
  import { correctPrintJob, type PrintJobOut } from "#lib/api/print-jobs.ts";
  import {
    linkPrintJob,
    listRequests,
    type RequestRow,
    unlinkPrintJob,
  } from "#lib/api/requests.ts";
  import RecentJobs, { type Fixes } from "#lib/components/printer/RecentJobs.svelte";
  import NextToPrintDialog, {
    type Option,
  } from "#lib/components/requests/NextToPrintDialog.svelte";
  import { progressText, STATUS_LABELS } from "#lib/requests/labels.ts";

  interface Props {
    jobs: PrintJobOut[];
    showPrinter: boolean;
    phone: boolean;
    /** Read the page's data again, after a fix. */
    onchanged: () => Promise<void>;
  }

  let { jobs, showPrinter, phone, onchanged }: Props = $props();

  let busy = $state(false);
  let failure = $state<string | null>(null);
  // Linking: the job, and the requests it can be linked to.
  let linking = $state<PrintJobOut | null>(null);
  let linkable = $state<RequestRow[]>([]);
  let linkFailure = $state<string | null>(null);

  async function run(change: () => Promise<unknown>): Promise<void> {
    busy = true;
    failure = null;
    try {
      await change();
      await onchanged();
    } catch (error) {
      failure = describeError(error);
    } finally {
      busy = false;
    }
  }

  async function startLinking(job: PrintJobOut): Promise<void> {
    failure = null;
    linkFailure = null;
    try {
      linkable = await listRequests({
        tab: "active",
        statuses: ["queued", "waiting_on_filament"],
        mine: false,
      });
      linking = job;
    } catch (error) {
      failure = describeError(error);
    }
  }

  function options(rows: RequestRow[]): Option[] {
    return rows.map((row) => ({
      id: row.id,
      name: `#${row.id} ${row.title}`,
      note: `${STATUS_LABELS[row.status]} · ${progressText(row.progress)?.printed ?? "Not started"}`,
    }));
  }

  async function link(job: PrintJobOut, requestId: number): Promise<void> {
    const row = linkable.find((found) => found.id === requestId);
    if (!row) return;
    busy = true;
    linkFailure = null;
    try {
      await linkPrintJob(requestId, row.status, job.id);
      linking = null;
      await onchanged();
    } catch (error) {
      linkFailure = describeError(error);
    } finally {
      busy = false;
    }
  }

  const fixes: Fixes = $derived({
    busy,
    link: (job) => void startLinking(job),
    unlink: (job) => {
      const found = job.request;
      if (found) void run(() => unlinkPrintJob(found.id, found.status, job.id));
    },
    correct: (job, result) => void run(() => correctPrintJob(job.id, result)),
  });
</script>

{#if failure}<p class="error" role="alert">{failure}</p>{/if}
<RecentJobs {jobs} {showPrinter} {phone} {fixes} oncorrected={onchanged} />

{#if linking}
  {@const job = linking}
  <NextToPrintDialog
    title="Link {job.name ?? 'this job'}"
    legend="Request"
    options={options(linkable)}
    jobCount={null}
    confirmLabel="Link"
    hint="It counts as if it had been linked while it printed: a finished job takes its share of the holds, and may finish the request."
    {busy}
    failure={linkFailure}
    onconfirm={(requestId) => link(job, requestId)}
    onclose={() => (linking = null)}
  />
{/if}

<style>
  .error {
    margin: 0;
  }
</style>

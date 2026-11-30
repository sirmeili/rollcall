<script lang="ts" module>
  import { listRequests, type RequestRow } from "#lib/api/requests.ts";

  /** The recorded print job to link. */
  export interface LinkableJob {
    id: number;
    name: string | null;
  }

  /** The requests a print job can be linked to: the Queued ones, and those waiting on
   * filament. */
  export function linkableRequests(): Promise<RequestRow[]> {
    return listRequests({
      tab: "active",
      statuses: ["queued", "waiting_on_filament"],
      mine: false,
    });
  }
</script>

<script lang="ts">
  /** "Link …": choose one of `requests` to link a print job to (#355), from the Printer
   * page's Recent print jobs or its current-job card. A refused link says why. */
  import { Action } from "#lib/action.svelte.ts";
  import { linkPrintJob } from "#lib/api/requests.ts";
  import NextToPrintDialog, {
    type Option,
  } from "#lib/components/requests/NextToPrintDialog.svelte";
  import { progressText, STATUS_LABELS } from "#lib/requests/labels.ts";

  interface Props {
    job: LinkableJob;
    requests: RequestRow[];
    /** After the link was made. */
    onlinked: () => Promise<void>;
    onclose: () => void;
  }

  let { job, requests, onlinked, onclose }: Props = $props();

  const linking = new Action();

  function options(rows: RequestRow[]): Option[] {
    return rows.map((row) => ({
      id: row.id,
      name: `#${row.id} ${row.title}`,
      note: `${STATUS_LABELS[row.status]} · ${progressText(row.progress)?.printed ?? "Not started"}`,
    }));
  }

  async function link(requestId: number): Promise<void> {
    const row = requests.find((found) => found.id === requestId);
    if (!row) return;
    await linking.run(async () => {
      await linkPrintJob(requestId, row.status, job.id);
      onclose();
      await onlinked();
    });
  }
</script>

<NextToPrintDialog
  title="Link {job.name ?? 'this print job'}"
  legend="Request"
  options={options(requests)}
  jobCount={null}
  confirmLabel="Link"
  hint="It counts as if it had been linked while it printed: a finished print job takes its share of the holds, and may finish the request."
  busy={linking.busy}
  failure={linking.failure}
  onconfirm={(requestId) => link(requestId)}
  {onclose}
/>

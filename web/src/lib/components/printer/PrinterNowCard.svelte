<script lang="ts">
  /** One printer on the Printer page: its link and its current job as last reported, with
   * the request it is for or "Link to a request", and its Next to print request with its badge, or "Nothing
   * marked". Greyed, with its last report time, while its link is down, so stale progress
   * isn't trusted. */
  import type { JobRequest, PrinterNow, SlotInUse } from "#lib/api/print-jobs.ts";
  import type { LinkableJob } from "#lib/components/printer/LinkJobDialog.svelte";
  import ProgressBadge from "#lib/components/requests/ProgressBadge.svelte";
  import PctBar from "#lib/components/ui/PctBar.svelte";
  import Ring from "#lib/components/ui/Ring.svelte";
  import { ago } from "#lib/devices.ts";
  import { JOB_STATE_LABELS, layerText, timeLeftText } from "#lib/print-jobs.ts";
  import { slotName } from "#lib/printers.ts";

  interface Props {
    printer: PrinterNow;
    /** The only printer: a larger panel. */
    single?: boolean;
    /** Choose a request to mark Next to print on it. */
    onmark?: (printer: PrinterNow) => void;
    /** Link its current job, which belongs to no request, to one. */
    onlink?: (job: LinkableJob) => void;
  }

  let { printer, single = false, onmark, onlink }: Props = $props();

  const job = $derived(printer.current_job);

  /** "AMS 1, slot 1 · Gray PLA Basic", or just the slot when its spool isn't known. */
  function inUseText(slot: SlotInUse): string {
    const name = slotName(slot.ams_index, slot.tray_index);
    return slot.product_name ? `${name} · ${slot.product_name}` : name;
  }
  const linkText = $derived(
    printer.online
      ? "Online"
      : printer.last_report_at
        ? `Last report ${ago(printer.last_report_at)}`
        : "No report yet",
  );
</script>

<section class="card" class:down={!printer.online} class:single aria-label={printer.name}>
  <div class="head">
    <h2>{printer.name}</h2>
    <span class="link"><span class="dot" aria-hidden="true"></span>{linkText}</span>
  </div>
  {#if job}
    <p class="label">Current print job</p>
    <p class="name">{job.name ?? "Unnamed print job"}</p>
    <span class="state {job.state}">{JOB_STATE_LABELS[job.state]}</span>
    {#if job.percent !== null}
      <PctBar pct={job.percent} />
    {/if}
    <dl class="facts">
      <div>
        <dt>Layer</dt>
        <dd>{layerText(job.layer, job.total_layers)}</dd>
      </div>
      <div>
        <dt>Time left</dt>
        <dd>{timeLeftText(job.remaining_minutes)}</dd>
      </div>
    </dl>
    {#if job.slot}
      <div class="inuse">
        {#if job.slot.color_rgba}<Ring rgba={job.slot.color_rgba} size="sm" />{/if}
        <span>{inUseText(job.slot)}</span>
      </div>
    {:else}
      <div class="inuse muted">No AMS slot in use</div>
    {/if}
    {#if job.request}
      <p class="forreq">
        For {@render requestLink(job.request)}
      </p>
    {:else if onlink && job.id !== null}
      {@const recorded = { id: job.id, name: job.name }}
      <div>
        <button type="button" class="small" onclick={() => onlink(recorded)}
          >Link to a request</button
        >
      </div>
    {/if}
  {:else}
    <p class="muted none">No print job reported yet.</p>
  {/if}
  <div class="next">
    <p class="label">Next to print</p>
    {#if printer.next_to_print}
      <p class="forreq">{@render requestLink(printer.next_to_print)}</p>
    {:else}
      <p class="muted none">Nothing marked</p>
    {/if}
    {#if onmark}
      <div>
        <button type="button" class="small" onclick={() => onmark(printer)}>Mark a request</button>
      </div>
    {/if}
  </div>
</section>

{#snippet requestLink(request: JobRequest)}
  <a href="/requests/{request.id}">#{request.id} {request.title}</a>
  <ProgressBadge progress={request.progress} />
{/snippet}

<style>
  .card {
    gap: 14px;
  }

  .down {
    opacity: 0.55;
    filter: grayscale(1);
  }

  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    justify-content: space-between;
    gap: 6px 12px;
  }

  h2 {
    margin: 0;
    font-size: 22px;
  }

  .link {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 13px;
    color: var(--muted);
  }

  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--okdot);
  }

  .down .dot {
    background: var(--muted);
  }

  .name {
    margin: 0;
    font-family: var(--font-head);
    font-size: 19px;
    font-weight: 600;
    overflow-wrap: anywhere;
  }

  .single .name {
    font-size: 24px;
  }

  .state {
    align-self: flex-start;
    font-size: 12px;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    padding: 4px 9px;
    border-radius: 6px;
    background: var(--chip);
  }

  .state.printing {
    background: var(--text);
    color: var(--bg);
  }

  .state.paused {
    background: var(--lowbg);
    color: var(--lowtext);
  }

  .state.finished {
    background: var(--okbg);
    color: var(--oktext);
  }

  .state.failed {
    background: var(--lowbg);
    color: var(--danger);
  }

  .facts {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 10px;
    margin: 0;
  }

  .facts div {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  dt {
    font-size: 12px;
    font-weight: 600;
    color: var(--muted);
    text-transform: uppercase;
    letter-spacing: 0.05em;
  }

  dd {
    margin: 0;
    font-family: var(--font-mono);
    font-size: 15px;
  }

  .inuse {
    display: flex;
    align-items: center;
    gap: 10px;
    font-size: 14px;
  }

  .none {
    margin: 0;
  }

  .next {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding-top: 12px;
    border-top: 1px solid var(--line);
  }

  .forreq {
    margin: 0;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 10px;
    font-size: 14px;
  }

  .forreq a {
    font-weight: 600;
    text-decoration: underline;
    overflow-wrap: anywhere;
  }
</style>

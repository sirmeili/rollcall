<script lang="ts">
  /** The share page: where a share from another app lands, once someone is signed in. It
   * asks a Requester sharing a link whether it's a print request or filament, goes straight
   * to a form when there is nothing to ask, or says why nothing can open. On a phone that
   * isn't paired, it says to set RollCall up first, without asking to sign in. */
  import { session } from "#lib/auth/session.svelte.ts";
  import { backCloses } from "#lib/phone/back-layer.svelte.ts";
  import { phone } from "#lib/phone/phone-state.svelte.ts";
  import { heldShare, leaveShare, openShareForm } from "#lib/share/held-share.svelte.ts";
  import { SET_UP_FIRST, shareStep, type ShareStep } from "#lib/share/share-step.ts";

  const step: ShareStep | null = $derived.by(() => {
    if (!heldShare.share) return null;
    if (!phone.paired) return { kind: "message", message: SET_UP_FIRST };
    return session.user ? shareStep(heldShare.share, session.user) : null;
  });

  // Nothing held (dropped already, or the page reached by Back): the opening screen.
  if (!heldShare.share) void leaveShare();

  backCloses(() => void leaveShare());

  $effect(() => {
    if (step?.kind === "open") void openShareForm(step.form);
  });
</script>

<svelte:head><title>Share · RollCall</title></svelte:head>

<div class="page">
  {#if step?.kind === "message"}
    <div class="pagehead"><h1>Share</h1></div>
    <section class="card">
      <p role="alert" class="error">{step.message}</p>
      <div class="actions">
        <button type="button" class="primary" onclick={() => void leaveShare()}>OK</button>
      </div>
    </section>
  {:else if step?.kind === "choose"}
    <div class="pagehead"><h1>Share</h1></div>
    <section class="card" aria-labelledby="share-choice">
      <h2 id="share-choice">What is this for?</h2>
      <div class="choices">
        <button type="button" class="primary" onclick={() => void openShareForm("request")}>
          Print request
        </button>
        <button type="button" class="primary" onclick={() => void openShareForm("shopping")}>
          Filament
        </button>
      </div>
      <div class="actions">
        <button type="button" onclick={() => void leaveShare()}>Cancel</button>
      </div>
    </section>
  {/if}
</div>

<style>
  .page {
    max-width: 560px;
  }

  h2 {
    margin: 0;
    font-family: var(--font-head);
    font-size: 20px;
  }

  .choices {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 12px;
  }

  .choices button {
    min-height: 56px;
  }

  .actions {
    display: flex;
    justify-content: flex-end;
  }
</style>

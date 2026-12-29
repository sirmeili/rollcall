<script lang="ts">
  /** One photo of the finished print, as a thumbnail that opens full size: in a browser, an
   * image in a link to it. The phone app's pages are on another site than the server, so it
   * downloads the photo with the session and Access headers instead, says when that is under
   * way or failed, and enlarges the photo in place. */
  import { fetchPhoto, type Photo, photoUrl } from "#lib/api/requests.ts";
  import PhotoViewer from "#lib/components/requests/PhotoViewer.svelte";
  import { bridge } from "#lib/phone/bridge.ts";

  interface Props {
    requestId: number;
    photo: Photo;
  }

  let { requestId, photo }: Props = $props();

  const app = bridge().app;
  // The same photo in a request loaded again keeps its ids, so it isn't downloaded again.
  const ofRequest = $derived(requestId);
  const photoId = $derived(photo.id);
  const url = $derived(photoUrl(ofRequest, photoId));

  let attempt = $state(0);
  /** The downloaded photo's object URL. */
  let src = $state<string | null>(null);
  let failed = $state(false);
  let enlarged = $state(false);

  $effect(() => {
    if (!app) return;
    void attempt;
    const abort = new AbortController();
    let objectUrl: string | null = null;
    src = null;
    failed = false;
    enlarged = false;
    // An answer after the photo is gone, or after Try again, is ignored.
    fetchPhoto(ofRequest, photoId, abort.signal).then(
      (blob) => {
        if (!abort.signal.aborted) src = objectUrl = URL.createObjectURL(blob);
      },
      () => {
        if (!abort.signal.aborted) failed = true;
      },
    );
    return () => {
      abort.abort();
      if (objectUrl) URL.revokeObjectURL(objectUrl);
    };
  });
</script>

{#if !app}
  <a class="frame" href={url} target="_blank" rel="noopener" title="Open {photo.name} full size">
    <img src={url} alt={photo.name} loading="lazy" />
  </a>
{:else if failed}
  <div class="frame note">
    <p role="alert">Couldn't load {photo.name}.</p>
    <button type="button" class="small" onclick={() => (attempt += 1)}>Try again</button>
  </div>
{:else if src}
  <button
    type="button"
    class="frame enlarge"
    aria-label="Enlarge {photo.name}"
    onclick={() => (enlarged = true)}
  >
    <img {src} alt={photo.name} onerror={() => (failed = true)} />
  </button>
  {#if enlarged}
    <PhotoViewer {src} name={photo.name} onclose={() => (enlarged = false)} />
  {/if}
{:else}
  <div class="frame note"><p role="status">Loading {photo.name}…</p></div>
{/if}

<style>
  .frame {
    display: block;
    border-radius: 10px;
    overflow: hidden;
    border: 1px solid var(--line);
    background: var(--chip);
    aspect-ratio: 1;
  }

  .enlarge {
    width: 100%;
    padding: 0;
  }

  .note {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
    padding: 8px;
    text-align: center;
    font-size: 13px;
  }

  .note p {
    margin: 0;
    max-width: 100%;
    overflow-wrap: anywhere;
  }

  img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
</style>

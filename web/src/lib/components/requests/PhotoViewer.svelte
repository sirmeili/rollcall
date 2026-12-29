<script lang="ts">
  /** A photo enlarged over the page, in the phone app. Close, a tap on the photo or the dimmed
   * page, Escape and the phone's Back close it. */
  import { keepTabInside } from "#lib/focus-trap.ts";
  import { backCloses } from "#lib/phone/back-layer.svelte.ts";

  interface Props {
    src: string;
    name: string;
    onclose: () => void;
  }

  let { src, name, onclose }: Props = $props();

  backCloses(() => onclose());

  let box: HTMLDivElement;

  $effect(() => {
    box.querySelector<HTMLElement>(".close")?.focus();
  });

  function keydown(event: KeyboardEvent): void {
    if (event.key === "Escape") {
      event.preventDefault();
      onclose();
      return;
    }
    keepTabInside(box, event);
  }
</script>

<div
  class="viewer"
  role="dialog"
  aria-modal="true"
  aria-label={name}
  tabindex="-1"
  bind:this={box}
  onkeydown={keydown}
>
  <button type="button" class="photo" aria-label="Close {name}" tabindex="-1" onclick={onclose}>
    <img {src} alt={name} />
  </button>
  <button type="button" class="close" onclick={onclose}>Close</button>
</div>

<style>
  .viewer {
    position: fixed;
    inset: 0;
    z-index: 51;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 12px;
    padding: calc(16px + env(safe-area-inset-top, 0px)) 16px
      calc(16px + env(safe-area-inset-bottom, 0px));
    background: rgba(28, 27, 25, 0.92);
  }

  .photo {
    flex: 1;
    min-height: 0;
    width: 100%;
    padding: 0;
    border: 0;
    background: none;
  }

  img {
    max-width: 100%;
    max-height: 100%;
    object-fit: contain;
  }
</style>

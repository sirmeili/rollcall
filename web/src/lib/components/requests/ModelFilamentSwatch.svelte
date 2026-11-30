<script lang="ts">
  /** A model filament's color as a small round swatch, named for screen readers; nothing
   * when the file doesn't give its color. */
  import type { ModelFilament } from "#lib/api/requests.ts";
  import { filamentName } from "#lib/requests/model-details.ts";

  interface Props {
    filament: ModelFilament;
  }

  let { filament }: Props = $props();
</script>

{#if filament.color}
  <span
    class="swatch"
    role="img"
    aria-label="{filamentName(filament.number)} color #{filament.color}"
    style:background="#{filament.color}"
  ></span>
{/if}

<style>
  .swatch {
    width: 16px;
    height: 16px;
    border-radius: 50%;
    border: 1px solid var(--line);
    flex: none;
  }
</style>

<script lang="ts">
  /** A catalog color's ring and name ("PLA Basic · Black"), with what goes after the name
   * and under it: on a product's collapsed row, in its Catalog color cell and in the
   * Catalog color dialog's link. */
  import type { Snippet } from "svelte";
  import { linkName } from "#lib/catalog-links.ts";
  import Ring from "#lib/components/ui/Ring.svelte";

  interface Props {
    /** The color's first hex (RRGGBB), for its ring; without one there is no ring. */
    hex: string | null | undefined;
    line: string | null;
    name: string | null;
    /** How a long name fits: cut short with an ellipsis, kept on one line, or wrapped. */
    fit?: "ellipsis" | "nowrap" | "wrap";
    /** The space between the name and what is under it, in px. */
    gap?: number;
    /** After the name, on its line. */
    children?: Snippet;
    /** Under the name. */
    sub?: Snippet;
  }

  let { hex, line, name, fit = "ellipsis", gap = 1, children, sub }: Props = $props();
</script>

{#if hex}<Ring rgba="{hex}FF" size="sm" />{/if}
<span class="t" style:gap="{gap}px">
  <span class="n" class:ellipsis={fit === "ellipsis"} class:nowrap={fit === "nowrap"}
    >{linkName(line, name)}{children ? " " : ""}{@render children?.()}</span
  >
  {@render sub?.()}
</span>

<style>
  .t {
    display: flex;
    flex-direction: column;
    min-width: 0;
    flex: 1;
  }

  .n {
    font-weight: 600;
  }

  .ellipsis {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .nowrap {
    white-space: nowrap;
  }
</style>

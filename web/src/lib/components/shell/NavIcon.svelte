<script lang="ts">
  import { NEW_SPOOL_PATH } from "#lib/nav.ts";

  // The menu's page and action icons (docs/mockups/mobile-web/PhoneMenu.dc.html), by link.
  let { href }: { href: string } = $props();
</script>

<svg
  width="20"
  height="20"
  viewBox="0 0 24 24"
  fill="none"
  stroke="currentColor"
  stroke-width="2"
  aria-hidden="true"
>
  {#if href === "/scan"}
    <!-- The Scan button's phone with NFC waves, drawn on a 48 grid. -->
    <g transform="scale(0.5)" stroke-width="5" stroke-linecap="round">
      <rect x="14" y="6" width="20" height="36" rx="4"></rect><path d="M21 37h6"></path>
      <path d="M38 18a9 9 0 0 1 0 12M42 14a15 15 0 0 1 0 20"></path>
    </g>
  {:else if href === NEW_SPOOL_PATH}
    <path d="M12 5v14M5 12h14" stroke-width="2.4" stroke-linecap="round"></path>
  {:else if href === "/"}
    <circle cx="12" cy="12" r="9"></circle><circle cx="12" cy="12" r="3"></circle>
  {:else if href === "/spools"}
    <path d="M8 6h13M8 12h13M8 18h13M3 6h.01M3 12h.01M3 18h.01"></path>
  {:else if href === "/products"}
    <path d="M20.6 13.4 13.4 20.6a2 2 0 0 1-2.8 0L3 13V3h10l7.6 7.6a2 2 0 0 1 0 2.8z"></path>
    <path d="M7.5 7.5h.01"></path>
  {:else if href === "/catalog"}
    <path
      d="M12 3a9 9 0 1 0 0 18c1.1 0 2-.9 2-2 0-.5-.2-1-.5-1.3-.3-.4-.5-.8-.5-1.3 0-1.1.9-2 2-2h2.4A4.6 4.6 0 0 0 21 9.8C21 6 17 3 12 3z"
    ></path>
    <circle cx="7.5" cy="11.5" r="1"></circle><circle cx="10.5" cy="7.5" r="1"></circle>
    <circle cx="15" cy="7.5" r="1"></circle>
  {:else if href === "/requests"}
    <path d="M6 9V3h12v6"></path><rect x="3" y="9" width="18" height="8" rx="2"></rect>
    <path d="M7 17v4h10v-4"></path>
  {:else if href === "/collections"}
    <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"></path>
  {:else if href === "/review"}
    <path d="M9 11l3 3L22 4"></path>
    <path d="M21 12v7a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h11"></path>
  {:else if href === "/shopping-list"}
    <circle cx="9" cy="20" r="1.5"></circle><circle cx="18" cy="20" r="1.5"></circle>
    <path d="M2 3h3l2.7 12.4a2 2 0 0 0 2 1.6h8.1a2 2 0 0 0 2-1.5L22 7H6"></path>
  {:else if href === "/activity"}
    <path d="M22 12h-4l-3 9L9 3l-3 9H2"></path>
  {:else if href === "/devices"}
    <rect x="5" y="2" width="14" height="20" rx="2"></rect><path d="M12 18h.01"></path>
  {:else if href === "/users"}
    <path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2"></path><circle cx="9" cy="7" r="4"></circle>
    <path d="M22 21v-2a4 4 0 0 0-3-3.9M16 3.1a4 4 0 0 1 0 7.8"></path>
  {:else}
    <circle cx="12" cy="12" r="3"></circle>
    <path
      d="M19.4 15a1.6 1.6 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.6 1.6 0 0 0-1.8-.3 1.6 1.6 0 0 0-1 1.5V21a2 2 0 0 1-4 0v-.1a1.6 1.6 0 0 0-1-1.5 1.6 1.6 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.6 1.6 0 0 0 .3-1.8 1.6 1.6 0 0 0-1.5-1H3a2 2 0 0 1 0-4h.1a1.6 1.6 0 0 0 1.5-1 1.6 1.6 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.6 1.6 0 0 0 1.8.3H9a1.6 1.6 0 0 0 1-1.5V3a2 2 0 0 1 4 0v.1a1.6 1.6 0 0 0 1 1.5 1.6 1.6 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.6 1.6 0 0 0-.3 1.8V9a1.6 1.6 0 0 0 1.5 1H21a2 2 0 0 1 0 4h-.1a1.6 1.6 0 0 0-1.5 1z"
    ></path>
  {/if}
</svg>

<script lang="ts">
  import "#lib/fonts.ts";
  import "../app.css";

  import type { Snippet } from "svelte";
  import { goto } from "$app/navigation";
  import { page } from "$app/state";
  import { guardRedirect, LOGIN_PATH, safeNext, SETUP_PATH } from "#lib/auth/redirect.ts";
  import { session } from "#lib/auth/session.svelte.ts";
  import Forbidden from "#lib/components/Forbidden.svelte";
  import Header from "#lib/components/Header.svelte";
  import LeaveWarning from "#lib/components/LeaveWarning.svelte";
  import StartScreen from "#lib/components/phone/StartScreen.svelte";
  import PhoneNav from "#lib/components/shell/PhoneNav.svelte";
  import PhoneTopBar from "#lib/components/shell/PhoneTopBar.svelte";
  import { mayOpen, pageTitle, SHARE_PATH } from "#lib/nav.ts";
  import { listenForBack } from "#lib/phone/back.ts";
  import { bridge } from "#lib/phone/bridge.ts";
  import { isPhonePath, phone } from "#lib/phone/phone-state.svelte.ts";
  import { seesEveryRequest } from "#lib/requests/access.ts";
  import { heldShare } from "#lib/share/held-share.svelte.ts";
  import { requestsBadge } from "#lib/requests-badge.svelte.ts";
  import { reviewBadge } from "#lib/review-badge.svelte.ts";
  import { shoppingBadge } from "#lib/shopping-badge.svelte.ts";
  import { theme } from "#lib/theme.svelte.ts";
  import { viewport } from "#lib/viewport.svelte.ts";

  let { children }: { children: Snippet } = $props();

  /** While the server cannot be reached, how often the sign-in check is tried again. */
  const RETRY_MS = 5000;

  // Applies the saved theme; the choice itself is on the Account page.
  theme();
  const screen = viewport();
  let loadError = $state<string | null>(null);
  // The phone app's start screen, shown once per launch until the app is ready.
  let started = $state(false);

  // True while the sign-in check runs, so nothing acts on it until its outcome is known.
  let checking = $state(false);

  async function load(): Promise<void> {
    checking = true;
    try {
      await session.load();
      loadError = null;
    } catch {
      loadError = "Cannot reach the server.";
    } finally {
      checking = false;
    }
  }

  // On a phone that isn't paired, the share page only says to set RollCall up first.
  const unpairedShare = $derived(!phone.paired && page.url.pathname === SHARE_PATH);
  // In the phone app, Scan and Pairing work without signing in (the phone is a scanner),
  // and until a server is chosen or the phone is paired there is no server to sign in to.
  const phonePage = $derived(
    phone.app &&
      (isPhonePath(page.url.pathname) || (!phone.paired && !phone.server) || unpairedShare),
  );
  // A phone being set up by signing in needs the sign-in even on Pairing.
  const wantsSession = $derived(
    !phonePage || (phone.app && !phone.paired && phone.server !== null),
  );
  // Ready: the pairing is loaded, for a paired phone the server has answered or not, and
  // the sign-in check has finished when the first page needs it (so the sign-in page never
  // flashes up while the check is still going).
  const startReady = $derived(
    phone.loaded &&
      (!phone.paired || phone.reach !== null) &&
      (!wantsSession || session.loaded || loadError !== null),
  );

  let openedAt = page.url.pathname;

  $effect(() => {
    if (phone.app && !phone.loaded) void phone.load();
  });

  // The phone's Back button and swipe-back gesture. A browser's Back is its own.
  $effect(() => listenForBack(() => phone.app && !started));

  // A tapped phone notification opens its page, instead of the opening screen. Signed out,
  // the sign-in check below asks to sign in first and comes back to it.
  $effect(() =>
    bridge().onNotificationOpen((path) => {
      openedAt = "";
      void goto(safeNext(path));
    }),
  );

  // A share from another app replaces what's on screen with the share page, which decides
  // what it opens. Signed out, the sign-in check below asks to sign in first and comes back.
  $effect(() =>
    bridge().onShare((share) => {
      openedAt = "";
      heldShare.hold(share);
      void goto(SHARE_PATH);
    }),
  );

  // A user's phone registers for phone notifications once its user is signed in.
  $effect(() => {
    if (session.user) void phone.session?.push.sync();
  });

  $effect(() => {
    if (!phone.app || !phone.loaded) return;
    // The opening screen is for a phone already set up when the app opened. One set up now
    // stays on Pairing, which asks where it opens.
    if (!phone.paired) openedAt = "";
    // Pairing, or the share page saying to set RollCall up first.
    const stay = page.url.pathname === "/pair" || unpairedShare;
    if (!phone.paired && !phone.server && !stay) {
      void goto("/pair", { replaceState: true });
    } else if (!phone.paired && phone.server && session.user && !stay) {
      // Signed in: finish setting the phone up.
      void goto("/pair", { replaceState: true });
    } else if (phone.paired && openedAt === "/") {
      // The app opens where this phone was set to: Scan (the default) or Inventory.
      openedAt = "";
      if (phone.openingPath !== "/") void goto(phone.openingPath, { replaceState: true });
    }
  });

  $effect(() => {
    if (phone.app && !phone.loaded) return;
    if (wantsSession && !session.loaded) void load();
  });

  // Not reached (a phone waking up before its Wi-Fi is back, a server restarting): try again
  // when the network returns and every few seconds, instead of waiting for a tap.
  $effect(() => {
    if (!loadError) return;
    const retry = () => void load();
    const timer = setInterval(retry, RETRY_MS);
    window.addEventListener("online", retry);
    return () => {
      clearInterval(timer);
      window.removeEventListener("online", retry);
    };
  });

  // Send signed-out visitors to the sign-in page, and signed-in ones away from it. A check
  // that could not reach the server says nothing about the sign-in, so it sends nobody.
  $effect(() => {
    if (phonePage || checking || loadError) return;
    const target = guardRedirect(
      page.url,
      session.user,
      session.loaded,
      session.expired,
      session.setup !== null,
    );
    if (target) void goto(target, { replaceState: true });
  });

  // The Review, Shopping list and Requests badges, refreshed on every page change. Only
  // Editors and Admins get the count of Submitted requests.
  $effect(() => {
    void page.url.pathname;
    if (session.user) {
      void reviewBadge.refresh();
      void shoppingBadge.refresh();
    }
    if (seesEveryRequest(session.user)) void requestsBadge.refresh();
    else requestsBadge.clear();
  });
</script>

<LeaveWarning />

{#if phone.app && !started}
  <StartScreen ready={startReady} ondone={() => (started = true)} />
{:else if phonePage}
  <main class:bare={page.url.pathname === "/scan"}>{@render children()}</main>
{:else if page.url.pathname === LOGIN_PATH || page.url.pathname === SETUP_PATH}
  <main class="centered">{@render children()}</main>
{:else if session.user}
  {#if screen.phone}
    <PhoneTopBar title={pageTitle(page.url.pathname)} />
  {:else}
    <Header
      user={session.user}
      pathname={page.url.pathname}
      reviewCount={reviewBadge.count}
      requestCount={requestsBadge.count}
      shoppingCount={shoppingBadge.count}
      scan={phone.app}
    />
  {/if}
  <main class:phone={screen.phone}>
    {#if mayOpen(session.user, page.url.pathname)}
      {@render children()}
    {:else}
      <Forbidden />
    {/if}
  </main>
  {#if screen.phone}
    <PhoneNav
      user={session.user}
      pathname={page.url.pathname}
      reviewCount={reviewBadge.count}
      requestCount={requestsBadge.count}
      shoppingCount={shoppingBadge.count}
      scan={phone.app && phone.paired}
    />
  {/if}
{:else if loadError}
  <main class="centered">
    <p role="alert" class="error">{loadError}</p>
    <button class="primary" onclick={load}>Try again</button>
    {#if phone.app}
      <!-- The way out when the paired server is gone: Pairing works without it. -->
      <a class="button" href="/pair">Phone pairing</a>
    {/if}
  </main>
{:else}
  <main class="centered"><p class="muted">Loading…</p></main>
{/if}

<style>
  main {
    max-width: 1240px;
    margin: 0 auto;
    padding: 32px 24px 56px;
  }

  main.bare {
    padding: 0;
  }

  /* Room for the bottom bar; the top bar shows the title, so the page's own stays for
     screen readers only. */
  main.phone {
    padding: 4px 16px calc(var(--bottom-bar) + 24px);
  }

  main.phone :global(.pagehead h1) {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip: rect(0 0 0 0);
    white-space: nowrap;
  }

  @media (max-width: 600px) {
    main {
      padding: 20px 16px 40px;
    }
  }

  .centered {
    display: grid;
    place-items: center;
    align-content: center;
    gap: 1rem;
    min-height: 80vh;
  }
</style>

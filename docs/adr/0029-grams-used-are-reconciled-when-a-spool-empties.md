# Grams used are reconciled to the spool when it empties, worked out live

A print job's grams used on a spool start as its figure from ADR-0019 (a hand correction, else the estimate, else the AMS figure). When the spool goes Empty, the figures of its jobs are scaled so they add up to what the spool held when tracking began, and the stats show the scaled figures. Nothing is stored: grams used, and the filament cost and each person's use built on them, are worked out from the jobs, the spool and its events whenever they are shown (#89).

What a spool held when tracking began:

- **Net weight**, for a spool known to be full: Received, Opened by a scan or by hand as its first event, or Accepted as new in Review.
- **The AMS's first remaining % times net weight**, for a spool the AMS saw first and nobody accepted as new.
- **Nothing to reconcile to**, for a spool with neither (such as a placeholder with no net weight): its jobs' figures stand.

A figure an Editor or Admin typed is never scaled, because it was weighed; only the other jobs on the spool share the difference. When the typed figures alone reach the total, the others get 0 g. A spool that empties with no jobs at all counts its whole total as Unassigned use on the day it went Empty, since the filament is gone whether or not it was printed.

We chose scaling over two alternatives. A single adjustment, dated the day the spool emptied and counted as Unassigned, would never change past numbers, but it piles a spool's error onto one day and onto nobody, so each person's use and each request's cost would stay as wrong as the AMS was. Giving the difference to the spool's last job is simple and unfair. The AMS's remaining % is jumpy and least accurate near the ends of a spool, and its net weight is the one exact figure there is, so the spool's total is trusted over its jobs' figures and the difference is spread where the filament was used.

Working it out live, not storing it, means undoing an Empty, correcting a job or changing a spool's start undoes or redoes the reconciliation with no migration or repair job.

## Consequences

- Past days, months, each person's use and each request's filament cost change when a spool empties, sometimes weeks after the jobs ran. The app says so beside the figures, so nobody settles up on a number they think is final.
- Figures on a spool still Open are provisional until it empties.
- A spool first seen by the AMS is only as good as the AMS's reading of it, unless someone accepts it as new.
- Stats cost a query over print jobs and spools each time they are shown, not a read of stored totals.

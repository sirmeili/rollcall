# Grams left is a figure on the spool, not part of the event log

A spool's grams left is stored on the spool and edited in place, like its location and notes, rather than derived from events (ADR-0001 keeps events for state changes only). The AMS sets it from the net weight times its remaining %, and the latest report wins over a figure an Admin typed. An Admin sets it by hand for spools the AMS doesn't see, such as TPU. We chose this for #77, so holds have grams to work against before anything measures usage, over recording usage events now: those would double-count against the AMS's remaining % on an Open spool.

## Amended for print jobs (#356, 2026-11-29)

What a print job used is a record on the print job, per spool it used, not events. It keeps both figures there are: the AMS figure, the drop in remaining % over the job times net weight, exactly as measured; and, for a job linked to a request, the estimate, its share of the request's holds on that spool's product. An Editor or Admin can set a figure by hand, which replaces both.

The estimate is the figure used whenever there is one, and only an unlinked job falls back to the AMS figure (a negative one counting as 0 g). The AMS reports whole percent and its remaining % proved jumpy in use: a short print often shows no drop, and a job can end with a higher figure than it started. The choice of figure is one function (`services/job_usage.used`), so it can change to the AMS first, or to the AMS once its drop is large enough, without touching anything else.

Grams left still come from the AMS for a spool it measures. A job's usage lowers grams left only on a spool the AMS doesn't measure, never below 0, and a later figure (an estimate set afterwards, or a hand correction) adjusts it by the difference. Usage events were rejected because they double-count against the remaining %: the AMS has already lowered grams left on the spools it measures. There is no Review item for an estimate that differs from the AMS: both figures are shown side by side instead.

## Consequences

- A change to grams left can't be undone and leaves no history.
- Holds are released on Done without recording what was used, so available grams read high until the AMS next reports, or until an Admin updates a spool that isn't in the AMS.
- A job's usage says where each figure came from, so a person knows how far to trust it.
- On a spool the AMS measures, the figure used and the change in grams left can disagree: grams left follows the AMS, the job's record follows the estimate.

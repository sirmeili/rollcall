# Collections live in Print Requests

A collection groups print requests and print jobs, including print jobs that no request asked for, such as test prints. Print jobs and their grams used and filament cost belong to Inventory; requests belong to Print Requests, which depends on Inventory and never the reverse (ADR-0014). Collections are part of Print Requests, the one module that can already see both.

We weighed a new module above both. It would keep a test print with no request out of Print Requests, but it adds a third module and a second place that depends on Inventory, for a feature that is mostly about requests. Putting collections in Inventory was ruled out, since Inventory would then have to know about requests.

## Consequences

- Inventory stays unaware of collections: a print job does not know its collection. Print Requests keeps the link from print jobs to collections, as it already keeps the link from print jobs to requests.
- A print job put in a collection directly is handled by Print Requests even though no request is involved.
- A print job put in a collection directly is its owner's use. Inventory learns that the way it learns a linked job's requester: through the hooks wired at start (ADR-0020).
- Collections' permissions and transactions follow Print Requests' own (ADR-0023).

# Machine tokens move requests and change holds by their role

An Editor or Admin machine token moves print requests and changes their holds as a signed-in Editor or Admin does, under the same pipeline rows and holding statuses, and each change is recorded under the token's name (#347). Before this, holds were a signed-in person's only ("tokens act for no one"), and only an Admin machine token could move a request, which history recorded as no one. Only the MOVE and HOLDS gates change: photos, the rest of the printing stage (Next to print, job counts, fixing print jobs, correcting usage) and editing a request stay a signed-in person's. The admin token still moves as an Admin, recorded as "a token", and changes no holds.

Why, from #83's implementation (2026-11-30):

- **The MCP server would otherwise offer tools no token can use.** `request_set_status` and the hold tools wrap the REST routes with no rules of their own (ADR-0027). With the old rules, the hold tools would be refused to every token and an Editor token would be refused every move, so an agent couldn't do what an Editor does.
- **Tokens are now recorded.** The reason tokens were kept out was that each change records who made it. Since #340 and #341 a machine token's write records the token and shows its name, even once it is revoked, so that reason no longer holds for moves and holds.
- **Changing only the routes MCP wraps.** Photos need an upload a person made, and the printing-stage fixes are corrections best made by someone looking at the printer, so those stay with people until a need shows up.

## Consequences

- REST and MCP change together: a Home Assistant or script token with the Editor role can now move a request from Queued on and change holds while it is Waiting on Filament or Queued; an Admin token can also Approve, Reject and change an Approved request's holds.
- A request read for an Editor or Admin token offers the moves its role may make and says it may change holds, as it does for a person of that role.
- Approve, Reject and the other moves before Queued stay an Admin's, whether a person or a token (ADR-0017).

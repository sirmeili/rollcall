# MCP tools call the REST services in process and are listed by role

The MCP server at `/mcp` (#83) runs in the same app as the REST API. Each tool calls the same service function as its REST route, in process, through the same role check, and returns the same JSON as that route's response model. A refusal comes back as a tool error with the same problem message REST gives. A machine token sees the tools its role allows over REST: a Viewer token gets only the read tools. MCP has no permissions or rules of its own. This is the first MCP server among the owner's apps, so it sets the pattern for the others.

Why, from #83's grilling (2026-11-29):

- **Roles, not scopes.** The archived spec gave each machine token a `read` or `write` scope. Tokens were built with a role instead (Viewer, Editor or Admin). A second permission axis would duplicate roles and could disagree with them, so the scopes were dropped.
- **In process, not loopback HTTP.** Calling `/api/v1` over HTTP from inside the app was rejected. It would add a second authentication hop, a network failure mode and serialisation for no gain, and it would blur which caller a write belongs to.
- **One result shape.** Returning the REST response models means a tool and its route can be tested against each other, so a rule added only to MCP shows up as a difference between them.

## Consequences

- A new REST rule reaches MCP automatically. A tool that needs a rule its route lacks means the route needs it too.
- A machine token's writes are recorded against the token, shown by its name, wherever a person would be recorded.
- `/mcp` is always on. Access depends only on machine tokens and `TRUSTED_NETWORKS` (ADR-0006).

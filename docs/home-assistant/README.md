# Home Assistant

RollCall publishes these entities through MQTT discovery, under one device, **RollCall**. Setting up the broker and the events is in [server/README.md](../../server/README.md#home-assistant).

| Entity | State | Attributes |
| --- | --- | --- |
| **Total spools**, **Total open**, **Total sealed** | Spool counts (sealed and open, not used up) | |
| **Low filament** | On while any product's sealed count is at or below its low-stock threshold | `products`, `count` |
| **Items in review** | The Review page's count | |
| ***Printer name* request**, one per printer | The title of the request one of the printer's print jobs is printing (paused included), or `None` | `requester`, `progress`, `priority`, `url` |

The request sensor's attributes are empty (`null`) while its state is `None`:

- `requester`: the requester's username;
- `progress`: "*k* of *N* printed", the current attempt's finished jobs and job count;
- `priority`: `urgent`, `normal` or `no_rush`;
- `url`: the request's page in the web app, when `PUBLIC_URL` is set.

Like the other entities it comes from the 5-second snapshot (ADR-0009): it changes within about 5 seconds of a print job starting or ending. A removed printer's sensor is removed.

[low-stock-automation.yaml](low-stock-automation.yaml) is an example automation for low stock.

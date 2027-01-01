# Deploying RollCall with Docker

RollCall runs as one container on an x86-64 Linux server with Docker and Docker Compose. The image is `ghcr.io/sirmeili/rollcall`, private, built and published by GitHub Actions: each release of RollCall, the phone app and the server together, publishes it under its version, and `latest` is the newest final release ([Updating](#updating) lists the tags). It holds the server and the built web app, runs as an unprivileged user (uid 10001), and keeps everything it writes on two volumes: the database and the nightly backups.

## What you need

- A Linux server with an x86-64 CPU, Docker Engine and the Compose plugin (`docker compose version` shows v2 or later).
- A GitHub personal access token (classic) with only the `read:packages` scope, to pull the private image. Make it under GitHub › Settings › Developer settings › Personal access tokens. It is used only for `docker login` on the server.
- The server's address on your LAN, and the range of your LAN (for example `192.168.1.0/24`).

## 1. Log in to the registry

On the server, once:

```sh
docker login ghcr.io --username sirmeili
```

Paste the token when asked for the password. Docker keeps it in `~/.docker/config.json`; only the user that runs `docker compose` needs it.

## 2. Get the Compose file and settings

```sh
sudo mkdir -p /opt/rollcall && sudo chown "$USER" /opt/rollcall && cd /opt/rollcall
curl -fsSLO https://raw.githubusercontent.com/sirmeili/rollcall/main/deploy/compose.yaml
curl -fsSL -o .env https://raw.githubusercontent.com/sirmeili/rollcall/main/deploy/.env.example
chmod 600 .env
```

Edit `.env`. At least:

- `TRUSTED_NETWORKS`: your LAN only, such as `192.168.1.0/24`. Bearer tokens (scanners, the phone app, Home Assistant), the API docs and first-start setup work only from here. The default allows every private range, which includes Docker's own networks, so narrow it.
- `SETTINGS_KEY`: recommended. It encrypts the secrets saved in the app (Home Assistant password and token, printer access codes, the tag key constant, the SMTP password). Set here, it is not stored on the data volume, so a copy of the volume or a backup does not hold it. Keep a copy somewhere safe, such as a password manager. Generate one with:

  ```sh
  python3 -c "import base64, secrets; print(base64.b64encode(secrets.token_bytes(32)).decode())"
  ```

- `COOKIE_SECURE`: `true` when you sign in through the HTTPS reverse proxy. To sign in over plain HTTP on the LAN (`http://server:8000`), for example before the proxy is ready, set `false`; browsers drop secure cookies over plain HTTP, so while it is `true` RollCall refuses sign-in there with a message to use the `https://` address.
- `TZ` and `BAMBU_KDF_SALT`: optional. Setup asks for them if they are not set here.
- Home Assistant and printer settings: optional, and easier to enter in the app later. Use IP addresses, not `.local` names, which the container may not resolve.

## 3. Start it

```sh
docker compose pull
docker compose up -d
docker compose ps        # STATUS shows "healthy" after a few seconds
docker compose logs rollcall | grep "setup code"
```

The last line shows this start's setup code, like `K7QM-X3RD-9PTA`. A new one is made at every start until setup is done.

## 4. First-start setup

From a computer on the LAN, open `http://<server>:8000` (with `COOKIE_SECURE=false`) or the HTTPS address through your proxy, if it is set up and your computer is on the LAN. The web app shows **Set up** instead of sign-in. Enter the setup code, the first Admin's username and password, and the time zone and tag key constant if asked. Setup signs you in and closes for good.

Five wrong codes in 15 minutes lock setup for a while; restarting the container (`docker compose restart`) clears that and makes a new code. If you ever lose every Admin account, reset one from the server:

```sh
docker compose exec rollcall rc-admin reset-password <username>
```

## 5. The reverse proxy

To use the web app away from home, put it behind your HTTPS reverse proxy (Caddy, Nginx Proxy Manager, Traefik or a Cloudflare Tunnel) pointing at `http://<server>:8000`.

- Set `FORWARDED_ALLOW_IPS` in `.env` to the proxy's address as RollCall sees it, then `docker compose up -d`. Without it, every visitor through the proxy looks like the proxy; if the proxy is on your LAN or in Docker, they would all look local.
  - A proxy on another machine: that machine's LAN address.
  - A proxy in Docker on the same server: its container address, fixed on a network it shares with RollCall (see [A Cloudflare Tunnel](#a-cloudflare-tunnel) for the steps, which suit any proxy in Docker). Check with `docker compose logs rollcall`, where each request line starts with the address it came from.
- Keep `COOKIE_SECURE=true` once you sign in through the proxy.
- Forward only `/` and `/api/v1`. RollCall refuses the scanner routes, bearer tokens, `/docs` and setup from outside `TRUSTED_NETWORKS` anyway.

Check it from outside your LAN (for example a phone on mobile data): the web app loads and you can sign in, while `https://<your address>/api/v1/setup` and `/docs` answer 404.

### A Cloudflare Tunnel

With a Cloudflare Tunnel, `cloudflared` is the proxy. Run it in Docker on the same server and give it a fixed address on a network it shares only with RollCall, so that address can be put in `FORWARDED_ALLOW_IPS`.

Do not trust the address RollCall sees when the tunnel points at the server's published port (`http://<server>:8000`): that is the gateway of `cloudflared`'s Docker network, such as `172.27.0.1`, and every container on that network arrives from it too, so any of them could claim any visitor address. Nor trust a whole Docker range such as `172.16.0.0/12`.

1. Make the shared network, once (in Portainer: Networks › Add network, driver `bridge`, subnet `172.30.0.0/24`, gateway `172.30.0.1`). Pick another range if this one is in use, and change the addresses below to match.

   ```sh
   docker network create --subnet 172.30.0.0/24 --gateway 172.30.0.1 rollcall-tunnel
   ```

2. Give `cloudflared` a fixed address on it. Keep any networks it already uses for other services:

   ```yaml
   services:
     cloudflared:
       image: cloudflare/cloudflared:<version>
       command: tunnel --no-autoupdate run --token ${token}
       restart: unless-stopped
       networks:
         rollcall-tunnel:
           ipv4_address: 172.30.0.10

   networks:
     rollcall-tunnel:
       external: true
       name: rollcall-tunnel
   ```

3. Add RollCall to the network. It needs no fixed address. Keep `default` in the list, or the service leaves its own network:

   ```yaml
   services:
     rollcall:
       # ...as in compose.yaml...
       networks:
         - default
         - rollcall-tunnel

   networks:
     rollcall-tunnel:
       external: true
       name: rollcall-tunnel
   ```

4. In the settings, set `FORWARDED_ALLOW_IPS=172.30.0.10` and `COOKIE_SECURE=true`, then restart RollCall (`docker compose up -d`, or Update the stack in Portainer).
5. In the Cloudflare dashboard (Zero Trust › Networks › Tunnels › the tunnel › Public Hostname), point the hostname at `http://rollcall:8000`. `cloudflared` finds RollCall by name on the shared network.
6. Recommended: put the hostname behind Cloudflare Access, so only the people you allow reach the sign-in page. RollCall's own checks still apply behind it. Everyone who opens RollCall from outside your home needs to be in the Allow policy, including each Requester you add on the Users page: without it they never reach the sign-in page.

Then check:

- Open the site through the tunnel; the newest request lines in RollCall's log start with `172.30.0.10`. If they show another address, the tunnel still goes through the published port (step 5).
- From outside your LAN (a phone on mobile data), `https://<hostname>/api/v1/setup` and `/docs` answer 404 (`{"detail":"Not Found"}`). From the LAN, `http://<server>:8000/api/v1/setup` answers `{"open": false, ...}`.
- Signing in through the `https://` hostname stays signed in after a reload.

With `COOKIE_SECURE=true`, browsers drop the sign-in cookie on `http://<server>:8000`, so RollCall refuses sign-in there and says to use the `https://` hostname. Without the next section, that sends you through Cloudflare even at home. Scanners and Home Assistant keep using `http://<server>:8000` on the LAN with their tokens. The name `rollcall` resolves only inside Docker.

### HTTPS at home with Traefik and split DNS

To reach the same `https://` hostname directly at home, run a reverse proxy on the LAN with a certificate for it, and have your home DNS answer the hostname with the server's LAN address ("split DNS"). Away from home, public DNS still sends it to Cloudflare. The same address then works everywhere, with one sign-in, and home traffic never leaves the house. These steps use Traefik v3 on the same server, with a Let's Encrypt wildcard certificate for every service behind it (`*.example.com`), obtained through Cloudflare's DNS so nothing needs to be open to the internet.

1. In Cloudflare (My Profile › API Tokens › Create Token › *Edit zone DNS*), make an API token for your zone only. Give it to Traefik as the `CF_DNS_API_TOKEN` environment variable (in Portainer, the stack's environment variables), never in a file in a repository.
2. Add to Traefik's compose file (static configuration as command flags):

   ```yaml
   services:
     traefik:
       image: traefik:v3.x          # a current v3 release
       command:
         - --providers.docker
         - --providers.docker.exposedbydefault=false
         - --entrypoints.http.address=:80
         - --entrypoints.https.address=:443
         - --entrypoints.https.http.tls.certresolver=cloudflare
         - --entrypoints.https.http.tls.domains[0].main=example.com
         - --entrypoints.https.http.tls.domains[0].sans=*.example.com
         - --certificatesresolvers.cloudflare.acme.email=you@example.com
         - --certificatesresolvers.cloudflare.acme.storage=/letsencrypt/acme.json
         - --certificatesresolvers.cloudflare.acme.dnschallenge.provider=cloudflare
         - --certificatesresolvers.cloudflare.acme.dnschallenge.resolvers=1.1.1.1:53,1.0.0.1:53
       environment:
         - CF_DNS_API_TOKEN=${CF_DNS_API_TOKEN}
       ports:
         - "80:80"
         - "443:443"
       volumes:
         - /var/run/docker.sock:/var/run/docker.sock:ro
         - letsencrypt:/letsencrypt
       networks:
         rollcall-tunnel:
           ipv4_address: 172.30.0.20

   networks:
     rollcall-tunnel:
       external: true
       name: rollcall-tunnel

   volumes:
     letsencrypt:
   ```

   - Both the service's `letsencrypt:/letsencrypt` line and the top-level `volumes:` block are needed. Without the folder, Traefik logs `open /letsencrypt/acme.json: no such file or directory` and gets no certificate.
   - `exposedbydefault=false` stops Traefik from routing every container (and logging `port is missing` for the ones without a web port). Each service you reach through Traefik then needs the `traefik.enable=true` label.
   - The wildcard covers one level of subdomains. Its private key, in `acme.json`, is valid for all of them: keep the volume private.
3. Add labels to the `rollcall` service:

   ```yaml
       labels:
         - traefik.enable=true
         - traefik.docker.network=rollcall-tunnel
         - traefik.http.routers.rollcall.rule=Host(`rollcall.example.com`)
         - traefik.http.routers.rollcall.entrypoints=https
         - traefik.http.services.rollcall.loadbalancer.server.port=8000
   ```

4. Trust both proxies: `FORWARDED_ALLOW_IPS=172.30.0.10,172.30.0.20`, then restart RollCall.
5. Check Traefik's log for the certificate (errors mention `acme` or `cloudflare`), or its dashboard's HTTP Routers.
6. Only then add the local DNS entry: `rollcall.example.com` → the server's LAN address, as a Host (A) record. On UniFi Network: Settings › Policy Engine › Policy Table › Create New Policy › DNS (9.x), or Settings › Routing › DNS (8.x). Each network's DHCP must hand out the gateway as its DNS server (DNS Server: Auto). Add one entry per service rather than a DNS wildcard, which would also capture subdomains Traefik does not serve.

Then check from the LAN:

- `nslookup rollcall.example.com` answers with the server's LAN address.
- `https://rollcall.example.com` opens with a valid certificate and no Cloudflare Access sign-in, and its request lines in RollCall's log start with `172.30.0.20`.
- `https://rollcall.example.com/api/v1/setup` answers `{"open": false, ...}`: RollCall sees your LAN address through Traefik.

Devices that skip your home DNS (Android's Private DNS, or a browser's secure DNS set to a fixed provider) still work, through Cloudflare. Pair the phone app with the `https://` hostname: at home its scans reach RollCall through Traefik with the phone's LAN address, and away from home its pages come through the tunnel.

### The phone app behind Cloudflare Access

The phone app cannot use Cloudflare Access's sign-in page, so it passes Access with a service token instead. RollCall keeps one token for all phones and hands it to each one on your home network; nobody types it on a phone. RollCall's own sign-in still applies behind it.

1. In Cloudflare Zero Trust, under Access (Service Auth, or Service credentials in newer dashboards) › Service Tokens, create a token, for example "RollCall phones", with the duration you want (a year is the default). Copy the Client ID and the Client Secret: the secret is shown only once.
2. On the RollCall application in Access, add a policy with the action **Service Auth** that includes that service token. Keep your existing Allow policy for people.
3. In RollCall, on the Settings page under Scanners, enter the Client ID and the Client Secret, and Save. Enter only the values, without the `CF-Access-Client-Id:` and `CF-Access-Client-Secret:` labels Cloudflare shows in front of them, and keep the secret's `cfast_` prefix (tokens made since August 2026 have one). The secret is stored encrypted and never shown again.
4. Open the app on each phone once at home. It fetches the token when it opens or comes back to the front and reaches RollCall at home; a phone paired from now on gets it when it pairs.

Then check from a phone on mobile data: the app's pages load (no Access sign-in), and Scan's header shows **Away**. A scan away from home is queued and sent the next time the phone is home: scanning stays on your home network.

To replace the token (or before it expires): make a new one in Cloudflare, add it to the Service Auth policy, save it in RollCall's Settings, and remove the old one from the policy once every phone has been opened at home. A phone that missed the change is let in again the next time it is home. Clearing the two fields in Settings takes the token off the phones the same way.


### ntfy (optional)

Phone notifications reach a phone through a UnifiedPush distributor app on it, usually [ntfy](https://ntfy.sh/) (see [android/README.md](../android/README.md#phone-notifications)). The ntfy app uses the public ntfy.sh server unless set to another. RollCall encrypts each push for the phone, so ntfy.sh sees only encrypted contents and the push's size and time. To keep even that at home, run your own ntfy server with the optional `ntfy` service in `compose.yaml`, reached through the tunnel so phones get pushes away from home too:

1. Pick a hostname for it, such as `ntfy.example.com`, and set it in `.env` (in Portainer, under the stack's Environment variables):

   ```sh
   NTFY_BASE_URL=https://ntfy.example.com
   ```

2. Add the `ntfy` service to the tunnel's network, as for RollCall in [A Cloudflare Tunnel](#a-cloudflare-tunnel), step 3:

   ```yaml
   services:
     ntfy:
       # ...as in compose.yaml...
       networks:
         - default
         - rollcall-tunnel
   ```

3. Start it: `docker compose --profile ntfy up -d` (in Portainer, add `COMPOSE_PROFILES=ntfy` to the stack's Environment variables and Update the stack).
4. In the Cloudflare dashboard, add a Public Hostname for `ntfy.example.com` on the same tunnel, pointing at `http://rollcall-ntfy:8080`.
5. Do not put this hostname behind Cloudflare Access: RollCall's server sends pushes to it, and the ntfy app keeps a connection open to it, and neither can sign in to Access. RollCall's pushes go to random topics and are encrypted, and ntfy's own [access control](https://docs.ntfy.sh/config/#access-control) can lock down everything else.
6. On each phone, in the ntfy app, set Settings › Default server to `https://ntfy.example.com`. On a phone already getting RollCall's notifications, also delete RollCall's subscription in the ntfy app. Then open RollCall: it registers with the new server.

Then check: `https://ntfy.example.com` opens ntfy's web app from a phone on mobile data, and a phone with RollCall registered shows a subscription to that server in the ntfy app.

### Firebase (optional)

Phones with the `google` flavor of the app (see [android/README.md](../android/README.md#flavors)) can get phone notifications through Google's own push service, Firebase Cloud Messaging (FCM), with nothing else to install. RollCall uses your own Firebase project, set up once on the Settings page. Without it, phones need ntfy (above) or another UnifiedPush distributor, and a phone with one installed keeps using it either way. FCM pushes aren't end-to-end encrypted: Google sees their text.

1. In the [Firebase console](https://console.firebase.google.com/), create a project, for example "RollCall". Google Analytics isn't needed: leave it off.
2. In the project's settings, under General › Your apps, add an Android app with the package name `io.github.sirmeili.rollcall`. Skip the remaining steps of the wizard (the SDK and the build plugin are already in the app).
3. Download that app's `google-services.json`. It isn't put in the app; it only holds four values RollCall needs. On the Settings page, under **Phone notifications**, enter:
   - **Firebase project ID**: `project_info.project_id`;
   - **App ID**: `client[0].client_info.mobilesdk_app_id`, like `1:123456789012:android:…`;
   - **API key**: `client[0].api_key[0].current_key`, starting `AIza`;
   - **Sender ID**: `project_info.project_number`.

   Then delete the file. None of these is secret: Firebase puts them in apps.
4. In the project's settings, under Cloud Messaging, check that **Firebase Cloud Messaging API (V1)** is enabled.
5. Under Service accounts, choose **Generate new private key**. On the Settings page, choose the downloaded JSON file for **Service-account key**: it shows the file's name and the service account's email. Save. It is stored encrypted and never shown again; delete the downloaded file and keep no other copy. (Or set all five as `FIREBASE_*` in `.env`; see [configuration.md](configuration.md).)
6. Open RollCall on each `google` phone, signed in. The app starts Firebase with the new settings. If Firebase was already running with other settings, the app restarts itself once, a brief flicker, to use them.

Then check, on a `google` phone without ntfy: its Settings say phone notifications work via Google, and **Send a test notification** arrives. A development build (`io.github.sirmeili.rollcall.debug`) needs its own Android app in the same project, added as in step 2; RollCall's settings hold one App ID, so test it with the debug app's App ID and put the release one back afterwards.

## 6. Scanners, the phone app and Home Assistant

- **Phone app and scanners**: on the Devices page, register a scanner and pair the phone with its QR code, from home. For the phone, use the `https://` hostname if you set up HTTPS at home (above), so the app works at home and away; otherwise `http://<server>:8000`, which works only at home. Scanners stay on the LAN.
- **Printers**: add them on the Devices page (or seed them once with `PRINTERS`).
- **Home Assistant**: enter the broker and Home Assistant settings on the Settings page, and make a machine token there for any script or automation that calls the API.

## With Portainer instead

Steps 1 to 4 work the same in Portainer, through its web UI:

- **Registry**: Registries › Add registry › Custom registry, with URL `ghcr.io`, authentication on, username `sirmeili` and the `read:packages` token as the password.
- **Stack**: Stacks › Add stack › Web editor, and paste `deploy/compose.yaml`. Change `env_file: .env` to `env_file: stack.env`: Portainer writes the stack's environment variables to `stack.env`, not `.env`. Add the settings from step 2 under Environment variables (Load variables from .env file accepts a filled-in copy of `.env.example`), then Deploy the stack.
- **Setup code**: Containers › rollcall › Logs, and search for `setup code`.
- **Commands** such as `rc-admin backup` or `rc-admin reset-password <username>`: Containers › rollcall › Console, with `/bin/sh`. `rc-admin restore --for-test` is for a test server only, never the live server (see [Restoring a backup](#restoring-a-backup)).
- **Changing a setting**: edit it under the stack's Environment variables, then Update the stack.
- **Updating**: make a backup from the Console, then, if the server is pinned to a version, change `ROLLCALL_TAG` under the stack's Environment variables, and Stacks › rollcall › Update the stack with Re-pull image turned on.
- **Restoring a backup** needs a shell on the server for the `docker run` command below; stop the stack from Portainer first and start it again afterwards.

## Backups

Every night at 03:00 in the server's time zone, RollCall copies its database to the backup volume with SQLite's online backup, and keeps the newest 14. Files are named by their UTC time, like `rollcall-20261110T090000Z.db`; those from before the RollCall names, `filament-<time>.db`, are counted among the 14 and age out with them. A failed backup is logged and tried again the next night, and each Admin who chose Backup failed in the Notifications list on Account is emailed the reason.

```sh
docker compose exec rollcall ls -l /backups          # list them
docker compose exec rollcall rc-admin backup          # make one now, e.g. before an upgrade
docker compose cp rollcall:/backups ./backups-copy    # copy them off the server
```

The backup volume is a Docker volume on the same disk by default. To keep backups on another disk, change `rollcall-backups:/backups` in `compose.yaml` to a path, such as `/mnt/backup/rollcall:/backups`, owned by uid 10001 (`sudo chown 10001:10001 /mnt/backup/rollcall`).

Backups hold the database only, not the model files and photos uploaded with print requests. Those are in `/data/request-files` on the data volume, each under a random name ([ADR 0018](adr/0018-request-photos-are-files-beside-model-files.md)); the database records which request each belongs to and its original name. A file or photo uploaded but never saved with a request is deleted once it is a day old, the next time anyone uploads one of the same kind. Copy them off the server alongside the backups:

```sh
docker compose cp rollcall:/data/request-files ./request-files-copy
```

To put them back, for example onto a new server after restoring a backup, run from the folder that holds `request-files-copy`:

```sh
docker compose stop rollcall
docker run --rm --user 10001 --entrypoint sh \
  -v rollcall-data:/data -v "$PWD/request-files-copy:/restore:ro" ghcr.io/sirmeili/rollcall:latest \
  -c 'mkdir -p /data/request-files && cp -r /restore/. /data/request-files/'
docker compose start rollcall
```

A request whose file is not there still opens, and its detail page says File missing.

Backups never contain the settings key. With `SETTINGS_KEY` in `.env`, keep `.env` (or the key) safe as well. Without it, the key is `/data/settings.key` on the data volume; copy it once with `docker compose cp rollcall:/data/settings.key ./settings.key` and store it apart from the backups. A backup restored without its key keeps everything except the saved secrets, which the Settings page then asks for again.

### Restoring a backup

```sh
cd /opt/rollcall
docker compose exec rollcall ls /backups      # choose one, e.g. rollcall-20261110T090000Z.db
docker compose stop rollcall
docker run --rm --user 10001 --entrypoint sh \
  -v rollcall-data:/data -v rollcall-backups:/backups ghcr.io/sirmeili/rollcall:latest \
  -c 'mkdir -p /data/before-restore && mv /data/rollcall.db* /data/filament.db* /data/before-restore/ 2>/dev/null; cp /backups/rollcall-20261110T090000Z.db /data/rollcall.db'
docker compose start rollcall
```

The database that was replaced, `rollcall.db` or, from before the RollCall names, `filament.db`, is kept in `/data/before-restore/` with its `-wal` and `-shm` files. A `filament-<time>.db` backup is restored the same way, to `/data/rollcall.db`. From 1.5.0, the server refuses a backup made by a release before 1.4.0: start 1.4.0 with it once first ([Updating](#updating)).

`rc-admin restore --for-test <backups directory>` is a test-server command, never for the live server. It replaces the database at `DATABASE_URL` with the newest backup in that directory, without keeping the old one, and leaves the backups untouched. It then removes what could reach the household:

- the email and Home Assistant settings;
- printers;
- machine tokens;
- push registrations;
- devices that no event names.

It revokes the other devices instead of deleting them, so their history stays. Users, spools, events, products, catalog links, print requests and the Firebase settings are kept. It doesn't migrate the database, so a backup from an older release keeps its schema.

## Updating

Update the server when a release of RollCall comes out. Each release is the phone app and the server together, at one version, and its GitHub release names the image's tags. Phones update themselves through Obtainium, so update the server around the same time: until then, Account on an updated phone notes that the server is on an older release. Nothing stops working meanwhile.

`ROLLCALL_TAG` in `.env` chooses the image the server runs. Left unset, it is `latest`.

| `ROLLCALL_TAG` | The image | Updates to |
| --- | --- | --- |
| `latest` | The newest final release. | Every final release, majors included. |
| `<major>.<minor>`, such as `1.4` | The newest final release of that minor version. | Its patch releases (`1.4.1`) only. Change it for `1.5` or `2.0`. |
| `<version>`, such as `1.4.0` | Exactly that final release. It never changes. | Nothing, until you change it. |
| `<version>-rc.<n>`, such as `1.4.0-rc.1` | A release candidate, for a test server only ([docs/releasing.md](releasing.md#testing-a-release-candidate)). | Nothing. |
| `main` | The newest merge to `main`, which no release checklist has run on. It reports `dev (<short commit>)` as its version. | Every merge, untested. Use it only to try unreleased work on purpose. |

Each merge to `main` is also tagged with its full commit SHA. To pin a version, set it, such as `ROLLCALL_TAG=1.4.0`, then `docker compose up -d`; to update a pinned server, change it to the new version. A major version can need more than pulling the image and restarting: read the release's notes before updating to one.

To update:

```sh
cd /opt/rollcall
docker compose exec rollcall rc-admin backup
docker compose pull
docker compose up -d
```

**From a release before 1.4.0, update to 1.4.0 first.** From 1.5.0, the server takes over only a database that 1.4.0 has used. It refuses any other: the container stops, `docker compose logs rollcall` says that the database can't be used, and the database is left as it was. Set `ROLLCALL_TAG=1.4.0`, run `docker compose up -d`, wait until `docker compose ps` shows it healthy, then go on to the newer release.

The server upgrades the database on start. Account then shows the server's version, such as **RollCall server 1.4.0**, as does `/api/v1/health`. To go back to an earlier release, set `ROLLCALL_TAG` in `.env` to its version and run `docker compose up -d`; a database already upgraded by a newer version may need the backup made before the update.

## Upgrading to the RollCall names

The first release with the RollCall names renames what the code called Filament Tracker. Update as usual ([Updating](#updating)), making the backup first, then do these by hand:

1. **Home Assistant automations**: the events are now `rollcall_spool_received`, `rollcall_spool_opened`, `rollcall_spool_emptied` and `rollcall_low_stock`, in place of the `filament_tracker_…` ones, and `rc-ha check --event` fires `rollcall_check`. Edit each automation that triggers on an old event name; the [example low-stock automation](home-assistant/low-stock-automation.yaml) already uses the new one.
2. **Home Assistant entities**: the device moves to the `rollcall` node, and the server clears the old `filament_tracker` node by itself, so Home Assistant removes the old entities and adds new ones. **Spools in review** is now **Items in review**, so its entity ID follows the new name. Check the dashboards and automations that use these entities, and redo any name, area or icon you changed on the old ones.
3. **Sign in again**: the session cookie is renamed, so everyone is signed out once, in each browser and on each phone.
4. **Theme and Inventory view**: each browser's saved theme and Inventory view go back to their defaults once. Choose them again.
5. **Your own scripts**: the commands are now `rc-admin`, `rc-sim`, `rc-printer`, `rc-ha` and `rc-fakeprinter` (a scheduled `docker compose exec rollcall ft-admin backup`, for example, becomes `rc-admin backup`), and the variables they read start `RC_` in place of `FT_`, such as `RC_TOKEN`, `RC_SERVER` and `RC_DEVICE_ID`; the old names are not read. A script that writes to the API with a machine token can send `X-Requested-With: rollcall`; `filament-tracker` still works for now.
6. **Phones**: update the app through the release, in Obtainium, as with any release. It installs over the current app and keeps its pairing, settings and queued scans.

Nothing else needs a change:

- **The database moves itself**: on its first start, the server renames `/data/filament.db`, with its `-wal` and `-shm` files, to `/data/rollcall.db`. If both exist, it uses `rollcall.db`, leaves `filament.db` untouched and says so in the log. If the move fails, the server doesn't start, and the log names the file. A `DATABASE_URL` of your own that names another file is left alone. `settings.key` keeps its name.
- **Backups**: new ones are named `rollcall-<time>.db`; the `filament-<time>.db` ones are kept and age out with them ([Backups](#backups)).
- **Tokens**: paired phones and scanners, and Home Assistant's machine token, keep working. New device tokens start `rcd_` and new machine tokens `rcm_`, in place of `ftd_` and `ftm_` ([ADR 0026](adr/0026-old-and-new-token-prefixes-and-write-header-side-by-side.md)).
- **Settings**: the server's own settings in `.env` and the Compose file keep their names. The examples now use `MQTT_USER=rollcall`, but the MQTT user you already have keeps working.

Going back to a release from before the RollCall names: that server reads `/data/filament.db`, not `rollcall.db`, so it would start empty. Restore the backup made before the update instead, as in [Restoring a backup](#restoring-a-backup), copying it to `/data/filament.db`.

## Logs and health

- `docker compose logs -f rollcall` shows requests, warnings and errors. Lines starting `rollcall:` are the front door's, such as when it starts the server again. The setup code appears there while setup is open. Passwords, tokens, access codes and the salt never do.
- `docker compose ps` shows the health check, which asks `/api/v1/health` every 30 seconds. The same address reports the Home Assistant links. A 502 saying that RollCall is starting or restarting means the front door is up and the Python server behind it isn't yet.

## How the image is built and checked

- `Dockerfile` at the repository root: Node 24 builds the web app (with npm 11.21.2, whose bundled packages have no known advisories), `uv` installs the server's locked dependencies, Rust builds the front door, and the final image is `python:3.12-slim` with Debian's security updates applied when it is built.
- The container runs two processes while the server moves to Rust ([ADR 0034](adr/0034-two-processes-behind-a-rust-front-door.md)): its entrypoint, `rollcall`, listens on port 8000 and runs the Python server, which makes the nightly backups, starting it again if it dies. To run something else in the image, use `docker compose exec`, or `docker run --entrypoint` as above.
- Base images are pinned by digest. To update one, pull the new tag, scan it (for example `docker scout cves --only-severity critical,high <image>`), and change the digest in `Dockerfile`.
- `deploy/test/compose.yaml` is the end-to-end test stack: the image with a Mosquitto broker. GitHub Actions runs `server/tests/deploy/test_compose_stack.py` against it on every pull request that changes the image and on every merge to `main` (first-start setup, the scan simulator driving Received, Opened and Empty, Home Assistant totals updating on the broker, a backup, a restart, the Python server's return after it is killed, and a clean stop). To run it locally from the repository root:

  ```sh
  docker build -t rollcall:test .
  cd server && RC_COMPOSE_STACK=1 uv run pytest tests/deploy --no-cov
  ```

- The same run includes the upgrade test, `server/tests/deploy/test_upgrade.py`: data added on a previous image (`PREVIOUS_IMAGE`, by default the image under test) is backed up, restored and scrubbed by the test server's `prepare` service (`deploy/candidate/compose.yaml`), and served by the image under test ([docs/testing.md](testing.md)).

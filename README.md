# meinvps

A self-hosted VPS control panel. Users sign up, deploy Linux servers (Ubuntu, Debian,
Alpine, Rocky), power them on/off, watch live CPU/memory/network usage and run shell
commands from a web console. They can also register domains and launch websites on
their servers: the panel installs the web server, sets up DNS and serves the site over
HTTPS automatically.

Each "VPS" is a resource-limited Docker container (CPU quota, memory cap, PID limit)
provisioned by the Rust API on the host's Docker engine.

```
 browser ──► frontend (Next.js :3000) ──► backend (Rust/axum :8080) ──► postgres:17-alpine
                         └──────────── meinvps-net ────────────┘
                                             │ docker.sock    │ writes caddy.json
                                             ▼                ▼
 visitors ──► caddy (:80/:443, HTTPS) ──► VPS containers on meinvps-vps-net
```

| Path        | What it is                                                         |
|-------------|--------------------------------------------------------------------|
| `backend/`  | Rust API: axum, sqlx (Postgres, migrations), bollard (Docker), JWT + Argon2 auth |
| `frontend/` | Next.js 16 app router UI; `/api/*` is proxied server-side to the backend |
| `docker-compose.yml` | Postgres, backend, frontend, Caddy and the two bridge networks |

## Run

1. Install Docker (Docker Desktop on Windows/macOS) and start it.
2. Create `.env` from `.env.example` and set a real `POSTGRES_PASSWORD` and a
   `JWT_SECRET` of 32+ characters.
3. Start the stack:

   ```sh
   docker compose up -d --build
   ```

4. Open http://localhost:3000, register, and deploy a server. The first deploy of an
   OS pulls its image, so it stays in `provisioning` for a little while.

Stop with `docker compose down` (add `-v` to also drop the database). VPS containers
are labelled `meinvps.managed=true`; delete them from the UI, or with
`docker rm -f $(docker ps -aq --filter label=meinvps.managed=true)`.

## Domains and websites

**Websites → Launch a website** runs the whole setup as a background job and shows
each step:

1. **Register domain** through the configured registrar (skipped for domains you own
   elsewhere).
2. **Install web server**: nginx inside the VPS, via apk, apt, dnf or yum (static sites only).
3. **Deploy starter page** to `/var/www/site/index.html`. You can edit site files from
   the website page afterwards.
4. **Configure DNS**: A records for the domain and `www` point to `PUBLIC_IP`. For a domain
   registered elsewhere, the panel checks what it resolves to and tells you what to change.
5. **Configure proxy & HTTPS**: Caddy routes the domain to the VPS and gets a Let's Encrypt
   certificate.
6. **Live.**

A site can be a **static site** (managed nginx) or **your own app**: Caddy proxies to a port
you run inside the VPS (listen on `0.0.0.0`). A failed step can be retried. Power-cycling a
server restarts its nginx.

### Registrars

| `REGISTRAR` | Behaviour |
|---|---|
| `local` (default) | Free `*.localhost` names. Browsers resolve them to 127.0.0.1, so a site is reachable at e.g. http://my-site.localhost on the machine running the stack. No DNS, served over HTTP. |
| `namecheap` | Real domains via the Namecheap API. Uses the **sandbox** unless `NAMECHEAP_SANDBOX=false`. Live purchases additionally need `REGISTRAR_ALLOW_PURCHASES=true`, and the user must confirm the charge in the UI. Needs the API credentials, `NAMECHEAP_CLIENT_IP` whitelisted at Namecheap, and the `REGISTRANT_*` contact. |

For public domains, the host needs `PUBLIC_IP` set, ports 80 and 443 reachable from the
internet, and preferably `ACME_EMAIL`. All settings are listed in `.env.example`.

## API

All routes are under `/api`. Routes other than health, plans, images and auth need
`Authorization: Bearer <token>`.

| Method | Path | |
|---|---|---|
| GET | `/health` | DB and Docker reachability |
| GET | `/plans`, `/images` | Available sizes and operating systems |
| POST | `/auth/register`, `/auth/login` | `{email, password}` → `{token, email}` |
| GET | `/me` | Current user |
| GET / POST | `/servers` | List / create `{name, image, plan}` (provisions asynchronously) |
| GET / DELETE | `/servers/{id}` | Details (status synced from Docker) / destroy |
| POST | `/servers/{id}/start` · `/stop` · `/restart` | Power actions |
| GET | `/servers/{id}/stats` | CPU %, memory, network, process count |
| POST | `/servers/{id}/exec` | `{command}` → `{output, exit_code}` (30 s timeout) |
| GET | `/registrar` | Active registrar, sandbox/charge flags, public IP |
| GET | `/domains/check?name=` | Availability and price |
| GET / POST | `/domains` | List / register `{name, years, accept_charge}` |
| POST | `/domains/external` | Add a domain registered elsewhere `{name}` |
| DELETE | `/domains/{id}` | Remove from the panel (does not cancel a registration) |
| GET / POST | `/websites` | List / launch `{server_id, domain, domain_mode: register\|existing\|external, stack: static\|app, port?, accept_charge?}` |
| GET / DELETE | `/websites/{id}` | Details and setup progress / delete |
| POST | `/websites/{id}/retry` | Re-run the setup job |
| GET / PUT | `/websites/{id}/files?path=` | Read / write a file under `/var/www/site` (static sites) |

## Local development

```sh
docker compose up -d db                  # or any Postgres
cd backend && DATABASE_URL=postgres://meinvps:<pw>@localhost:5432/meinvps \
  JWT_SECRET=<32+ chars> cargo run       # expose db's 5432 port for this
cd frontend && BACKEND_URL=http://localhost:8080 npm run dev
```

## Security notes

- The backend mounts `/var/run/docker.sock`, which is root-equivalent on the host.
  Only expose the panel to people you trust, and put it behind HTTPS.
- Containers share the host kernel: this is isolation good enough for a lab or a
  trusted team, not for hostile tenants. For that, swap `backend/src/docker.rs` for a
  KVM/Firecracker driver.
- The backend port is bound to `127.0.0.1` only; the public entry point is the frontend.
- Caddy sits only on the VPS network, and its admin API listens on localhost inside its
  own container, so tenant servers cannot reconfigure the proxy.
- With a live registrar, any panel user can spend money on the registrar account
  (after confirming). Keep `REGISTRAR_ALLOW_PURCHASES=false` unless you trust every user.

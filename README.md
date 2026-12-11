# meinvps

A self-hosted VPS control panel. Users sign up, deploy Linux servers (Ubuntu, Debian,
Alpine, Rocky), power them on/off, watch live CPU/memory/network usage and run shell
commands from a web console.

Each "VPS" is a resource-limited Docker container (CPU quota, memory cap, PID limit)
provisioned by the Rust API on the host's Docker engine.

```
 browser ──► frontend (Next.js :3000) ──► backend (Rust/axum :8080) ──► postgres:17-alpine
                         └──────────── meinvps-net ────────────┘
                                             │ docker.sock
                                             ▼
                              VPS containers on meinvps-vps-net
```

| Path        | What it is                                                         |
|-------------|--------------------------------------------------------------------|
| `backend/`  | Rust API: axum, sqlx (Postgres, migrations), bollard (Docker), JWT + Argon2 auth |
| `frontend/` | Next.js 16 app router UI; `/api/*` is proxied server-side to the backend |
| `docker-compose.yml` | Postgres, backend, frontend and the two bridge networks |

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

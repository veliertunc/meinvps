CREATE TABLE IF NOT EXISTS users (
    id            UUID PRIMARY KEY,
    email         TEXT NOT NULL UNIQUE,
    password_hash TEXT NOT NULL,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS servers (
    id           UUID PRIMARY KEY,
    user_id      UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name         TEXT NOT NULL,
    image        TEXT NOT NULL,
    plan         TEXT NOT NULL,
    cpus         DOUBLE PRECISION NOT NULL,
    memory_mb    INTEGER NOT NULL,
    container_id TEXT,
    status       TEXT NOT NULL DEFAULT 'provisioning',
    ip_address   TEXT,
    error        TEXT,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (user_id, name)
);

CREATE INDEX IF NOT EXISTS servers_user_id_idx ON servers(user_id);

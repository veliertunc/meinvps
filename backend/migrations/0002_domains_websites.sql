CREATE TABLE IF NOT EXISTS domains (
    id            UUID PRIMARY KEY,
    user_id       UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name          TEXT NOT NULL UNIQUE,
    -- local | namecheap | external
    provider      TEXT NOT NULL,
    -- pending | registered | failed
    status        TEXT NOT NULL,
    years         INTEGER NOT NULL DEFAULT 1,
    registered_at TIMESTAMPTZ,
    expires_at    TIMESTAMPTZ,
    error         TEXT,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS domains_user_id_idx ON domains(user_id);

CREATE TABLE IF NOT EXISTS websites (
    id         UUID PRIMARY KEY,
    user_id    UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    server_id  UUID NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
    -- NO ACTION: a domain in use cannot be removed, but a user delete cascades both.
    domain_id  UUID NOT NULL UNIQUE REFERENCES domains(id),
    -- static (nginx serving /var/www/site) | app (proxy to a port the user runs)
    stack      TEXT NOT NULL,
    port       INTEGER NOT NULL,
    -- pending | registering_domain | installing_webserver | deploying_content
    -- | configuring_dns | configuring_proxy | live | error
    status     TEXT NOT NULL DEFAULT 'pending',
    error      TEXT,
    -- step that was running when status became 'error'
    failed_step TEXT,
    dns_note   TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS websites_user_id_idx ON websites(user_id);
CREATE INDEX IF NOT EXISTS websites_server_id_idx ON websites(server_id);

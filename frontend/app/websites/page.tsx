"use client";

import Link from "next/link";
import { useRouter } from "next/navigation";
import { useCallback, useEffect, useMemo, useState } from "react";
import {
  api,
  formatPrice,
  getToken,
  type Availability,
  type Domain,
  type RegistrarInfo,
  type Server,
  type Website,
} from "@/lib/api";
import TopBar from "@/lib/TopBar";

type Mode = "register" | "existing" | "external";

export default function WebsitesPage() {
  const router = useRouter();
  const [ready, setReady] = useState(false);
  const [sites, setSites] = useState<Website[]>([]);
  const [servers, setServers] = useState<Server[]>([]);
  const [domains, setDomains] = useState<Domain[]>([]);
  const [registrar, setRegistrar] = useState<RegistrarInfo | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  // wizard state
  const [serverId, setServerId] = useState("");
  const [mode, setMode] = useState<Mode>("register");
  const [domain, setDomain] = useState("");
  const [existing, setExisting] = useState("");
  const [check, setCheck] = useState<Availability | null>(null);
  const [acceptCharge, setAcceptCharge] = useState(false);
  const [stack, setStack] = useState<"static" | "app">("static");
  const [port, setPort] = useState(3000);

  const load = useCallback(async () => {
    try {
      const [w, s, d] = await Promise.all([
        api<Website[]>("/websites"),
        api<Server[]>("/servers"),
        api<Domain[]>("/domains"),
      ]);
      setSites(w);
      setServers(s);
      setDomains(d);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to load");
    }
  }, []);

  useEffect(() => {
    if (!getToken()) {
      router.replace("/login");
      return;
    }
    setReady(true);
    api<RegistrarInfo>("/registrar").then(setRegistrar).catch(() => {});
    load();
    const t = setInterval(load, 3000);
    return () => clearInterval(t);
  }, [router, load]);

  const running = useMemo(() => servers.filter((s) => s.status === "running"), [servers]);
  const freeDomains = useMemo(() => {
    const used = new Set(sites.map((s) => s.domain_id));
    return domains.filter((d) => d.status === "registered" && !used.has(d.id));
  }, [domains, sites]);

  useEffect(() => {
    if (!serverId && running[0]) setServerId(running[0].id);
  }, [running, serverId]);
  useEffect(() => {
    if (!existing && freeDomains[0]) setExisting(freeDomains[0].name);
  }, [freeDomains, existing]);

  function fullName(raw: string) {
    const name = raw.trim().toLowerCase();
    return registrar?.local_suffix && name && !name.includes(".") ? `${name}.${registrar.local_suffix}` : name;
  }

  // Live availability check while typing a name to register.
  useEffect(() => {
    setCheck(null);
    setAcceptCharge(false);
    if (mode !== "register" || !domain.trim()) return;
    const name = fullName(domain);
    const t = setTimeout(() => {
      api<Availability>(`/domains/check?name=${encodeURIComponent(name)}`)
        .then(setCheck)
        .catch((err) =>
          setCheck({ name, available: false, premium: false, price: null, currency: null, reason: err.message }),
        );
    }, 400);
    return () => clearTimeout(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [domain, mode, registrar]);

  async function create(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const name = mode === "existing" ? existing : fullName(domain);
      const site = await api<Website>("/websites", {
        method: "POST",
        body: {
          server_id: serverId,
          domain: name,
          domain_mode: mode,
          accept_charge: acceptCharge,
          stack,
          port: stack === "app" ? port : undefined,
        },
      });
      router.push(`/websites/${site.id}`);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not create website");
      setBusy(false);
    }
  }

  if (!ready) return null;
  const charges = registrar?.charges ?? false;
  const canSubmit =
    !!serverId &&
    !busy &&
    (mode === "existing"
      ? !!existing
      : mode === "external"
        ? !!domain.trim()
        : !!check?.available && (!charges || acceptCharge));

  return (
    <>
      <TopBar />
      <main className="container">
        <section className="panel">
          <h2>Launch a website</h2>
          {running.length === 0 ? (
            <p className="muted">
              You need a running server first. <Link href="/">Deploy one</Link>.
            </p>
          ) : (
            <form onSubmit={create}>
              <div className="grid">
                <div>
                  <label htmlFor="server">Server</label>
                  <select id="server" value={serverId} onChange={(e) => setServerId(e.target.value)}>
                    {running.map((s) => (
                      <option key={s.id} value={s.id}>
                        {s.name} ({s.image})
                      </option>
                    ))}
                  </select>
                </div>
                <div>
                  <label>What to serve</label>
                  <div className="segmented">
                    <button type="button" className={stack === "static" ? "on" : ""} onClick={() => setStack("static")}>
                      Static site (nginx)
                    </button>
                    <button type="button" className={stack === "app" ? "on" : ""} onClick={() => setStack("app")}>
                      My app on a port
                    </button>
                  </div>
                </div>
                {stack === "app" && (
                  <div>
                    <label htmlFor="port">App port inside the server</label>
                    <input id="port" type="number" min={1} max={65535} value={port} onChange={(e) => setPort(Number(e.target.value))} />
                  </div>
                )}
              </div>

              <div style={{ marginTop: 16 }}>
                <label>Domain</label>
                <div className="segmented" style={{ marginBottom: 10 }}>
                  <button type="button" className={mode === "register" ? "on" : ""} onClick={() => setMode("register")}>
                    Register a new domain
                  </button>
                  <button
                    type="button"
                    className={mode === "existing" ? "on" : ""}
                    onClick={() => setMode("existing")}
                    disabled={freeDomains.length === 0}
                  >
                    One of my domains
                  </button>
                  <button type="button" className={mode === "external" ? "on" : ""} onClick={() => setMode("external")}>
                    Domain I own elsewhere
                  </button>
                </div>

                {mode === "existing" ? (
                  <select value={existing} onChange={(e) => setExisting(e.target.value)}>
                    {freeDomains.map((d) => (
                      <option key={d.id} value={d.name}>{d.name}</option>
                    ))}
                  </select>
                ) : (
                  <input
                    required
                    placeholder={
                      mode === "register" && registrar?.local_suffix ? `my-site (→ my-site.${registrar.local_suffix})` : "example.com"
                    }
                    value={domain}
                    onChange={(e) => setDomain(e.target.value)}
                  />
                )}

                {mode === "register" && check && (
                  <p className={check.available ? "ok" : "error"} style={{ marginBottom: 0 }}>
                    {check.name}:{" "}
                    {check.available
                      ? `available${check.premium ? " (premium)" : ""}${formatPrice(check) ? ` · ${formatPrice(check)}` : ""}`
                      : `not available (${check.reason})`}
                  </p>
                )}
                {mode === "register" && charges && check?.available && (
                  <label className="checkbox" style={{ marginTop: 10 }}>
                    <input type="checkbox" checked={acceptCharge} onChange={(e) => setAcceptCharge(e.target.checked)} />
                    I understand registering {check.name} charges the registrar account
                    {check.price ? ` about ${check.price.toFixed(2)} ${check.currency ?? "USD"}` : ""} and cannot be undone.
                  </label>
                )}
                {mode === "external" && (
                  <p className="muted" style={{ marginBottom: 0 }}>
                    You will point its A records at {registrar?.public_ip ?? "this host's public IP"} at your DNS provider.
                  </p>
                )}
              </div>

              <div className="row" style={{ marginTop: 16 }}>
                <button className="primary" type="submit" disabled={!canSubmit}>
                  {busy ? "Starting…" : "Launch website"}
                </button>
                <span className="muted">
                  Setup registers the domain, installs the web server, configures DNS and HTTPS automatically.
                </span>
              </div>
            </form>
          )}
          {error && <div className="error">{error}</div>}
        </section>

        <section className="panel">
          <h2>Your websites</h2>
          {sites.length === 0 ? (
            <p className="muted">No websites yet.</p>
          ) : (
            <table>
              <thead>
                <tr>
                  <th>Domain</th>
                  <th>Status</th>
                  <th>Server</th>
                  <th>Type</th>
                  <th>URL</th>
                </tr>
              </thead>
              <tbody>
                {sites.map((s) => (
                  <tr key={s.id}>
                    <td><Link href={`/websites/${s.id}`}>{s.domain}</Link></td>
                    <td>
                      <span className={`badge ${s.status}`} title={s.error ?? undefined}>
                        {s.status.replaceAll("_", " ")}
                      </span>
                    </td>
                    <td className="muted">{s.server_name}</td>
                    <td className="muted">{s.stack === "static" ? "static" : `app :${s.port}`}</td>
                    <td>
                      {s.status === "live" ? (
                        <a href={s.url} target="_blank" rel="noreferrer">{s.url}</a>
                      ) : (
                        <span className="muted">—</span>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </section>
      </main>
    </>
  );
}

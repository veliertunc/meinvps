"use client";

import { useRouter } from "next/navigation";
import { useCallback, useEffect, useState } from "react";
import {
  api,
  formatPrice,
  getToken,
  type Availability,
  type Domain,
  type RegistrarInfo,
} from "@/lib/api";
import TopBar from "@/lib/TopBar";

export default function DomainsPage() {
  const router = useRouter();
  const [ready, setReady] = useState(false);
  const [registrar, setRegistrar] = useState<RegistrarInfo | null>(null);
  const [domains, setDomains] = useState<Domain[]>([]);
  const [error, setError] = useState<string | null>(null);

  const [query, setQuery] = useState("");
  const [result, setResult] = useState<Availability | null>(null);
  const [years, setYears] = useState(1);
  const [acceptCharge, setAcceptCharge] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);

  const [external, setExternal] = useState("");

  const load = useCallback(async () => {
    try {
      setDomains(await api<Domain[]>("/domains"));
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to load domains");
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
  }, [router, load]);

  async function search(e: React.FormEvent) {
    e.preventDefault();
    let name = query.trim().toLowerCase();
    if (!name) return;
    if (registrar?.local_suffix && !name.includes(".")) name = `${name}.${registrar.local_suffix}`;
    setBusy("check");
    setError(null);
    setResult(null);
    setAcceptCharge(false);
    try {
      setResult(await api<Availability>(`/domains/check?name=${encodeURIComponent(name)}`));
    } catch (err) {
      setError(err instanceof Error ? err.message : "Check failed");
    } finally {
      setBusy(null);
    }
  }

  async function register() {
    if (!result) return;
    setBusy("register");
    setError(null);
    try {
      await api<Domain>("/domains", {
        method: "POST",
        body: { name: result.name, years, accept_charge: acceptCharge },
      });
      setResult(null);
      setQuery("");
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Registration failed");
    } finally {
      setBusy(null);
    }
  }

  async function addExternal(e: React.FormEvent) {
    e.preventDefault();
    setBusy("external");
    setError(null);
    try {
      await api<Domain>("/domains/external", { method: "POST", body: { name: external } });
      setExternal("");
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not add domain");
    } finally {
      setBusy(null);
    }
  }

  async function remove(d: Domain) {
    const extra = d.provider === "namecheap" ? " This does not cancel the registration at the registrar." : "";
    if (!confirm(`Remove ${d.name} from your account?${extra}`)) return;
    setBusy(d.id);
    setError(null);
    try {
      await api(`/domains/${d.id}`, { method: "DELETE" });
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Delete failed");
    } finally {
      setBusy(null);
    }
  }

  if (!ready) return null;
  const charges = registrar?.charges ?? false;

  return (
    <>
      <TopBar />
      <main className="container">
        <section className="panel">
          <h2>Register a domain</h2>
          {registrar && (
            <div className="notice info">
              {registrar.provider === "local" ? (
                <>
                  Registrar: <b>local</b>. Names end in <code>.{registrar.local_suffix}</code>, are free, and
                  resolve to this machine in any browser. Set <code>REGISTRAR=namecheap</code> to register real
                  domains.
                </>
              ) : (
                <>
                  Registrar: <b>Namecheap</b>
                  {registrar.sandbox ? " (sandbox: test registrations, no charge)" : " (live: registrations are charged)"}.
                </>
              )}
            </div>
          )}
          <form onSubmit={search} className="row">
            <input
              style={{ flex: 1, minWidth: 240 }}
              placeholder={registrar?.local_suffix ? `my-site.${registrar.local_suffix}` : "example.com"}
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
            <button className="primary" type="submit" disabled={busy === "check"}>
              {busy === "check" ? "Checking…" : "Check availability"}
            </button>
          </form>

          {result && (
            <div className="notice" style={{ borderLeftColor: result.available ? "var(--green)" : "var(--red)" }}>
              <div className="row">
                <b>{result.name}</b>
                {result.available ? (
                  <span className="ok">
                    available{result.premium ? " (premium)" : ""} {formatPrice(result) && `· ${formatPrice(result)}`}
                  </span>
                ) : (
                  <span className="error" style={{ margin: 0 }}>not available: {result.reason}</span>
                )}
              </div>
              {result.available && (
                <div style={{ marginTop: 12 }}>
                  <div className="row">
                    <label htmlFor="years" style={{ margin: 0 }}>Years</label>
                    <select id="years" style={{ width: 90 }} value={years} onChange={(e) => setYears(Number(e.target.value))}>
                      {[1, 2, 3, 5, 10].map((y) => (
                        <option key={y} value={y}>{y}</option>
                      ))}
                    </select>
                    <button
                      className="primary"
                      disabled={busy === "register" || (charges && !acceptCharge)}
                      onClick={register}
                    >
                      {busy === "register" ? "Registering…" : "Register"}
                    </button>
                  </div>
                  {charges && (
                    <label className="checkbox" style={{ marginTop: 10 }}>
                      <input type="checkbox" checked={acceptCharge} onChange={(e) => setAcceptCharge(e.target.checked)} />
                      I understand this charges the registrar account
                      {result.price ? ` about ${(result.price * years).toFixed(2)} ${result.currency ?? "USD"}` : ""} and
                      cannot be undone.
                    </label>
                  )}
                </div>
              )}
            </div>
          )}
          {error && <div className="error">{error}</div>}
        </section>

        <section className="panel">
          <h2>Use a domain you already own</h2>
          <p className="muted" style={{ marginTop: 0 }}>
            Add a domain registered elsewhere. You keep managing its DNS; the website setup tells you which A record to
            create.
          </p>
          <form onSubmit={addExternal} className="row">
            <input
              style={{ flex: 1, minWidth: 240 }}
              placeholder="example.org"
              required
              value={external}
              onChange={(e) => setExternal(e.target.value)}
            />
            <button type="submit" disabled={busy === "external"}>Add domain</button>
          </form>
        </section>

        <section className="panel">
          <h2>Your domains</h2>
          {domains.length === 0 ? (
            <p className="muted">No domains yet.</p>
          ) : (
            <table>
              <thead>
                <tr>
                  <th>Domain</th>
                  <th>Status</th>
                  <th>Source</th>
                  <th>Expires</th>
                  <th></th>
                </tr>
              </thead>
              <tbody>
                {domains.map((d) => (
                  <tr key={d.id}>
                    <td>{d.name}</td>
                    <td>
                      <span className={`badge ${d.status}`} title={d.error ?? undefined}>{d.status}</span>
                    </td>
                    <td className="muted">{d.provider}</td>
                    <td className="muted">{d.expires_at ? new Date(d.expires_at).toLocaleDateString() : "—"}</td>
                    <td style={{ textAlign: "right" }}>
                      <button className="small danger" disabled={busy === d.id} onClick={() => remove(d)}>
                        Remove
                      </button>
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

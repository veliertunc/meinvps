"use client";

import Link from "next/link";
import { useRouter } from "next/navigation";
import { useCallback, useEffect, useState } from "react";
import { api, getToken, type OsImage, type Plan, type Server } from "@/lib/api";
import TopBar from "@/lib/TopBar";

export default function Dashboard() {
  const router = useRouter();
  const [servers, setServers] = useState<Server[]>([]);
  const [plans, setPlans] = useState<Plan[]>([]);
  const [images, setImages] = useState<OsImage[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [ready, setReady] = useState(false);

  const [name, setName] = useState("");
  const [image, setImage] = useState("");
  const [plan, setPlan] = useState("");

  const load = useCallback(async () => {
    try {
      setServers(await api<Server[]>("/servers"));
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to load servers");
    }
  }, []);

  useEffect(() => {
    if (!getToken()) {
      router.replace("/login");
      return;
    }
    setReady(true);
    Promise.all([api<Plan[]>("/plans"), api<OsImage[]>("/images")]).then(([p, i]) => {
      setPlans(p);
      setImages(i);
      setPlan(p[1]?.id ?? p[0]?.id ?? "");
      setImage(i[0]?.id ?? "");
    });
    load();
    const t = setInterval(load, 4000);
    return () => clearInterval(t);
  }, [router, load]);

  async function create(e: React.FormEvent) {
    e.preventDefault();
    setBusy("create");
    setError(null);
    try {
      await api<Server>("/servers", { method: "POST", body: { name, image, plan } });
      setName("");
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Create failed");
    } finally {
      setBusy(null);
    }
  }

  async function action(id: string, act: "start" | "stop" | "restart" | "delete") {
    if (act === "delete" && !confirm("Delete this server permanently? All data in it is lost.")) return;
    setBusy(id);
    setError(null);
    try {
      if (act === "delete") await api(`/servers/${id}`, { method: "DELETE" });
      else await api(`/servers/${id}/${act}`, { method: "POST" });
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Action failed");
    } finally {
      setBusy(null);
    }
  }

  if (!ready) return null;

  return (
    <>
      <TopBar />
      <main className="container">
        <section className="panel">
          <h2>Deploy a new server</h2>
          <form onSubmit={create} className="grid" style={{ alignItems: "end" }}>
            <div>
              <label htmlFor="name">Hostname</label>
              <input
                id="name"
                required
                pattern="[a-z0-9]([a-z0-9\-]{0,30}[a-z0-9])?"
                placeholder="web-01"
                value={name}
                onChange={(e) => setName(e.target.value.toLowerCase())}
              />
            </div>
            <div>
              <label htmlFor="image">Operating system</label>
              <select id="image" value={image} onChange={(e) => setImage(e.target.value)}>
                {images.map((i) => (
                  <option key={i.id} value={i.id}>{i.name}</option>
                ))}
              </select>
            </div>
            <div>
              <label htmlFor="plan">Plan</label>
              <select id="plan" value={plan} onChange={(e) => setPlan(e.target.value)}>
                {plans.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.name} — {p.cpus} vCPU / {p.memory_mb} MiB
                  </option>
                ))}
              </select>
            </div>
            <button className="primary" type="submit" disabled={busy === "create"}>
              {busy === "create" ? "Deploying…" : "Deploy"}
            </button>
          </form>
          {error && <div className="error">{error}</div>}
        </section>

        <section className="panel">
          <h2>Your servers</h2>
          {servers.length === 0 ? (
            <p className="muted">No servers yet. Deploy your first one above.</p>
          ) : (
            <table>
              <thead>
                <tr>
                  <th>Name</th>
                  <th>Status</th>
                  <th>OS</th>
                  <th>Resources</th>
                  <th>Private IP</th>
                  <th></th>
                </tr>
              </thead>
              <tbody>
                {servers.map((s) => (
                  <tr key={s.id}>
                    <td><Link href={`/servers/${s.id}`}>{s.name}</Link></td>
                    <td>
                      <span className={`badge ${s.status}`} title={s.error ?? undefined}>{s.status}</span>
                    </td>
                    <td className="muted">{s.image}</td>
                    <td className="muted">{s.cpus} vCPU · {s.memory_mb} MiB</td>
                    <td className="muted">{s.ip_address ?? "—"}</td>
                    <td>
                      <div className="row" style={{ justifyContent: "flex-end" }}>
                        {s.status === "running" ? (
                          <>
                            <button className="small" disabled={busy === s.id} onClick={() => action(s.id, "restart")}>Restart</button>
                            <button className="small" disabled={busy === s.id} onClick={() => action(s.id, "stop")}>Stop</button>
                          </>
                        ) : (
                          <button
                            className="small"
                            disabled={busy === s.id || !s.container_id || s.status === "missing"}
                            onClick={() => action(s.id, "start")}
                          >
                            Start
                          </button>
                        )}
                        <button className="small danger" disabled={busy === s.id} onClick={() => action(s.id, "delete")}>Delete</button>
                      </div>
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

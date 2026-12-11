"use client";

import Link from "next/link";
import { useParams, useRouter } from "next/navigation";
import { useCallback, useEffect, useState } from "react";
import { api, getToken, type Website } from "@/lib/api";
import SetupProgress from "@/lib/SetupProgress";
import TopBar from "@/lib/TopBar";

export default function WebsitePage() {
  const { id } = useParams<{ id: string }>();
  const router = useRouter();
  const [site, setSite] = useState<Website | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const [path, setPath] = useState("index.html");
  const [content, setContent] = useState("");
  const [loadedPath, setLoadedPath] = useState<string | null>(null);
  const [fileMsg, setFileMsg] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      setSite(await api<Website>(`/websites/${id}`));
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to load website");
    }
  }, [id]);

  useEffect(() => {
    if (!getToken()) {
      router.replace("/login");
      return;
    }
    load();
    const t = setInterval(load, 2000);
    return () => clearInterval(t);
  }, [router, load]);

  const openFile = useCallback(
    async (p: string) => {
      setFileMsg(null);
      try {
        const f = await api<{ path: string; content: string }>(`/websites/${id}/files?path=${encodeURIComponent(p)}`);
        setContent(f.content);
        setLoadedPath(p);
      } catch (err) {
        if (err instanceof Error && err.message === "not found") {
          setContent("");
          setLoadedPath(p);
          setFileMsg(`${p} does not exist yet; saving creates it.`);
        } else {
          setFileMsg(err instanceof Error ? err.message : "Could not open file");
        }
      }
    },
    [id],
  );

  // Open index.html once the static site is live.
  useEffect(() => {
    if (site?.status === "live" && site.stack === "static" && loadedPath === null) openFile("index.html");
  }, [site, loadedPath, openFile]);

  async function save() {
    setFileMsg(null);
    try {
      await api(`/websites/${id}/files`, { method: "PUT", body: { path, content } });
      setLoadedPath(path);
      setFileMsg(`Saved ${path}.`);
    } catch (err) {
      setFileMsg(err instanceof Error ? err.message : "Save failed");
    }
  }

  async function retry() {
    setBusy(true);
    setError(null);
    try {
      setSite(await api<Website>(`/websites/${id}/retry`, { method: "POST" }));
    } catch (err) {
      setError(err instanceof Error ? err.message : "Retry failed");
    } finally {
      setBusy(false);
    }
  }

  async function remove() {
    if (!confirm("Delete this website? The domain stays in your account and the files stay on the server.")) return;
    setBusy(true);
    try {
      await api(`/websites/${id}`, { method: "DELETE" });
      router.replace("/websites");
    } catch (err) {
      setError(err instanceof Error ? err.message : "Delete failed");
      setBusy(false);
    }
  }

  return (
    <>
      <TopBar />
      <main className="container">
        <p><Link href="/websites">← All websites</Link></p>
        {error && <div className="error">{error}</div>}
        {!site ? (
          <p className="muted">Loading…</p>
        ) : (
          <>
            <section className="panel">
              <div className="row" style={{ marginBottom: 16 }}>
                <h2 style={{ margin: 0 }}>{site.domain}</h2>
                <span className={`badge ${site.status}`}>{site.status.replaceAll("_", " ")}</span>
                <span className="spacer" />
                {(site.status === "error" || site.status === "live") && (
                  <button disabled={busy} onClick={retry}>
                    {site.status === "error" ? "Retry setup" : "Re-run setup"}
                  </button>
                )}
                <button className="danger" disabled={busy} onClick={remove}>Delete</button>
              </div>

              <div className="grid" style={{ alignItems: "start" }}>
                <SetupProgress site={site} />
                <dl className="kv">
                  <dt>URL</dt>
                  <dd>
                    {site.status === "live" ? (
                      <a href={site.url} target="_blank" rel="noreferrer">{site.url}</a>
                    ) : (
                      site.url
                    )}
                  </dd>
                  <dt>Server</dt>
                  <dd><Link href={`/servers/${site.server_id}`}>{site.server_name}</Link></dd>
                  <dt>Type</dt>
                  <dd>{site.stack === "static" ? "Static site (nginx, /var/www/site)" : `App on port ${site.port}`}</dd>
                  <dt>Domain source</dt>
                  <dd>{site.domain_provider}</dd>
                </dl>
              </div>

              {site.error && <div className="notice" style={{ borderLeftColor: "var(--red)" }}>{site.error}</div>}
              {site.dns_note && <div className="notice info">{site.dns_note}</div>}
              {site.status === "live" && site.stack === "app" && (
                <div className="notice info">
                  Run your app inside {site.server_name} listening on <code>0.0.0.0:{site.port}</code>; the proxy forwards{" "}
                  {site.domain} to it.
                </div>
              )}
            </section>

            {site.stack === "static" && site.status === "live" && (
              <section className="panel">
                <h2>Site files</h2>
                <div className="row" style={{ marginBottom: 8 }}>
                  <input style={{ flex: 1, minWidth: 200 }} value={path} onChange={(e) => setPath(e.target.value)} />
                  <button onClick={() => openFile(path)}>Open</button>
                  <button className="primary" onClick={save}>Save</button>
                </div>
                <textarea
                  className="editor"
                  value={content}
                  onChange={(e) => setContent(e.target.value)}
                  spellCheck={false}
                />
                <p className="muted" style={{ marginBottom: 0 }}>
                  {fileMsg ?? (loadedPath ? `Editing /var/www/site/${loadedPath}` : "")}
                </p>
              </section>
            )}
          </>
        )}
      </main>
    </>
  );
}

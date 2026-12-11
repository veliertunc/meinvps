"use client";

import Link from "next/link";
import { useParams, useRouter } from "next/navigation";
import { useCallback, useEffect, useRef, useState } from "react";
import { api, formatBytes, getToken, type Server, type Stats } from "@/lib/api";
import TopBar from "@/lib/TopBar";

type ConsoleLine = { kind: "cmd" | "out" | "exit"; text: string };

export default function ServerPage() {
  const { id } = useParams<{ id: string }>();
  const router = useRouter();
  const [server, setServer] = useState<Server | null>(null);
  const [stats, setStats] = useState<Stats | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const [lines, setLines] = useState<ConsoleLine[]>([]);
  const [command, setCommand] = useState("");
  const [history, setHistory] = useState<string[]>([]);
  const [histIdx, setHistIdx] = useState(-1);
  const [running, setRunning] = useState(false);
  const consoleRef = useRef<HTMLDivElement>(null);

  const load = useCallback(async () => {
    try {
      const s = await api<Server>(`/servers/${id}`);
      setServer(s);
      if (s.status === "running") setStats(await api<Stats>(`/servers/${id}/stats`));
      else setStats(null);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to load server");
    }
  }, [id]);

  useEffect(() => {
    if (!getToken()) {
      router.replace("/login");
      return;
    }
    load();
    const t = setInterval(load, 3000);
    return () => clearInterval(t);
  }, [router, load]);

  useEffect(() => {
    consoleRef.current?.scrollTo(0, consoleRef.current.scrollHeight);
  }, [lines]);

  async function power(act: "start" | "stop" | "restart" | "delete") {
    if (act === "delete" && !confirm("Delete this server permanently? All data in it is lost.")) return;
    setBusy(true);
    setError(null);
    try {
      if (act === "delete") {
        await api(`/servers/${id}`, { method: "DELETE" });
        router.replace("/");
        return;
      }
      setServer(await api<Server>(`/servers/${id}/${act}`, { method: "POST" }));
    } catch (err) {
      setError(err instanceof Error ? err.message : "Action failed");
    } finally {
      setBusy(false);
    }
  }

  async function run(e: React.FormEvent) {
    e.preventDefault();
    const cmd = command.trim();
    if (!cmd) return;
    if (cmd === "clear") {
      setLines([]);
      setCommand("");
      return;
    }
    setRunning(true);
    setHistory((h) => [cmd, ...h.filter((x) => x !== cmd)].slice(0, 50));
    setHistIdx(-1);
    setCommand("");
    setLines((l) => [...l, { kind: "cmd", text: `root@${server?.name}:~# ${cmd}` }]);
    try {
      const res = await api<{ output: string; exit_code: number | null }>(`/servers/${id}/exec`, {
        method: "POST",
        body: { command: cmd },
      });
      setLines((l) => [
        ...l,
        ...(res.output ? [{ kind: "out" as const, text: res.output.replace(/\n$/, "") }] : []),
        ...(res.exit_code ? [{ kind: "exit" as const, text: `[exit ${res.exit_code}]` }] : []),
      ]);
    } catch (err) {
      setLines((l) => [...l, { kind: "exit", text: `error: ${err instanceof Error ? err.message : err}` }]);
    } finally {
      setRunning(false);
    }
  }

  function onKey(e: React.KeyboardEvent<HTMLInputElement>) {
    if (e.key === "ArrowUp" && history.length) {
      e.preventDefault();
      const i = Math.min(histIdx + 1, history.length - 1);
      setHistIdx(i);
      setCommand(history[i]);
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      const i = histIdx - 1;
      setHistIdx(Math.max(i, -1));
      setCommand(i >= 0 ? history[i] : "");
    }
  }

  const memPct =
    stats && stats.memory_limit_bytes ? (stats.memory_usage_bytes / stats.memory_limit_bytes) * 100 : 0;
  const cpuPct = stats && server ? Math.min(stats.cpu_percent / server.cpus, 100) : 0;

  return (
    <>
      <TopBar />
      <main className="container">
        <p><Link href="/">← All servers</Link></p>
        {error && <div className="error">{error}</div>}
        {!server ? (
          <p className="muted">Loading…</p>
        ) : (
          <>
            <section className="panel">
              <div className="row" style={{ marginBottom: 16 }}>
                <h2 style={{ margin: 0 }}>{server.name}</h2>
                <span className={`badge ${server.status}`}>{server.status}</span>
                <span className="spacer" />
                {server.status === "running" ? (
                  <>
                    <button disabled={busy} onClick={() => power("restart")}>Restart</button>
                    <button disabled={busy} onClick={() => power("stop")}>Stop</button>
                  </>
                ) : (
                  <button
                    disabled={busy || !server.container_id || server.status === "missing"}
                    onClick={() => power("start")}
                  >
                    Start
                  </button>
                )}
                <button className="danger" disabled={busy} onClick={() => power("delete")}>Delete</button>
              </div>
              {server.error && <div className="error">Provisioning error: {server.error}</div>}
              <dl className="kv">
                <dt>ID</dt><dd>{server.id}</dd>
                <dt>Operating system</dt><dd>{server.image}</dd>
                <dt>Plan</dt><dd>{server.plan} ({server.cpus} vCPU / {server.memory_mb} MiB)</dd>
                <dt>Private IP</dt><dd>{server.ip_address ?? "—"}</dd>
                <dt>Container</dt><dd>{server.container_id?.slice(0, 12) ?? "—"}</dd>
                <dt>Created</dt><dd>{new Date(server.created_at).toLocaleString()}</dd>
              </dl>
            </section>

            <section className="panel">
              <h2>Live usage</h2>
              {stats ? (
                <div className="grid">
                  <div className="stat">
                    <div className="muted">CPU</div>
                    <div className="value">{stats.cpu_percent.toFixed(1)}%</div>
                    <div className="bar"><div style={{ width: `${cpuPct}%` }} /></div>
                  </div>
                  <div className="stat">
                    <div className="muted">Memory</div>
                    <div className="value">{formatBytes(stats.memory_usage_bytes)}</div>
                    <div className="muted">of {formatBytes(stats.memory_limit_bytes)}</div>
                    <div className="bar"><div style={{ width: `${memPct}%` }} /></div>
                  </div>
                  <div className="stat">
                    <div className="muted">Network in / out</div>
                    <div className="value">{formatBytes(stats.network_rx_bytes)}</div>
                    <div className="muted">{formatBytes(stats.network_tx_bytes)} sent</div>
                  </div>
                  <div className="stat">
                    <div className="muted">Processes</div>
                    <div className="value">{stats.pids}</div>
                  </div>
                </div>
              ) : (
                <p className="muted">Usage is shown while the server is running.</p>
              )}
            </section>

            <section className="panel">
              <h2>Console</h2>
              <div className="console" ref={consoleRef}>
                {lines.length === 0 && (
                  <span className="muted">Run shell commands as root inside the server. Type “clear” to reset.</span>
                )}
                {lines.map((l, i) => (
                  <div key={i} className={l.kind}>{l.text}</div>
                ))}
              </div>
              <form className="console-input" onSubmit={run}>
                <input
                  value={command}
                  onChange={(e) => setCommand(e.target.value)}
                  onKeyDown={onKey}
                  placeholder={server.status === "running" ? "uname -a" : "Start the server to use the console"}
                  disabled={server.status !== "running" || running}
                  autoComplete="off"
                  spellCheck={false}
                />
                <button className="primary" type="submit" disabled={server.status !== "running" || running}>
                  {running ? "Running…" : "Run"}
                </button>
              </form>
            </section>
          </>
        )}
      </main>
    </>
  );
}

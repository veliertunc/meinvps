"use client";

import { useRouter } from "next/navigation";
import { useState } from "react";
import { api, setSession } from "@/lib/api";

export default function LoginPage() {
  const router = useRouter();
  const [mode, setMode] = useState<"login" | "register">("login");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const res = await api<{ token: string; email: string }>(`/auth/${mode}`, {
        method: "POST",
        body: { email, password },
      });
      setSession(res.token, res.email);
      router.replace("/");
    } catch (err) {
      setError(
        err instanceof Error
          ? err.message === "unauthorized"
            ? "Invalid email or password"
            : err.message
          : "Request failed",
      );
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="panel auth-card">
      <div className="brand" style={{ marginBottom: 16 }}>
        mein<span>vps</span>
      </div>
      <h2>{mode === "login" ? "Sign in" : "Create account"}</h2>
      <form onSubmit={submit}>
        <div>
          <label htmlFor="email">Email</label>
          <input id="email" type="email" required value={email} onChange={(e) => setEmail(e.target.value)} />
        </div>
        <div>
          <label htmlFor="password">Password (min. 8 characters)</label>
          <input
            id="password"
            type="password"
            required
            minLength={8}
            value={password}
            onChange={(e) => setPassword(e.target.value)}
          />
        </div>
        {error && <div className="error">{error}</div>}
        <button className="primary" type="submit" disabled={busy} style={{ width: "100%" }}>
          {busy ? "Please wait…" : mode === "login" ? "Sign in" : "Register"}
        </button>
        <p className="muted">
          {mode === "login" ? "No account yet? " : "Already registered? "}
          <a
            href="#"
            onClick={(e) => {
              e.preventDefault();
              setMode(mode === "login" ? "register" : "login");
              setError(null);
            }}
          >
            {mode === "login" ? "Register" : "Sign in"}
          </a>
        </p>
      </form>
    </div>
  );
}

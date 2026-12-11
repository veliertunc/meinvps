export type Server = {
  id: string;
  name: string;
  image: string;
  plan: string;
  cpus: number;
  memory_mb: number;
  container_id: string | null;
  status: string;
  ip_address: string | null;
  error: string | null;
  created_at: string;
};

export type Plan = { id: string; name: string; cpus: number; memory_mb: number };
export type OsImage = { id: string; name: string };

export type Stats = {
  cpu_percent: number;
  memory_usage_bytes: number;
  memory_limit_bytes: number;
  network_rx_bytes: number;
  network_tx_bytes: number;
  pids: number;
};

const TOKEN_KEY = "meinvps.token";
const EMAIL_KEY = "meinvps.email";

export function getToken(): string | null {
  if (typeof window === "undefined") return null;
  return localStorage.getItem(TOKEN_KEY);
}

export function getEmail(): string | null {
  if (typeof window === "undefined") return null;
  return localStorage.getItem(EMAIL_KEY);
}

export function setSession(token: string, email: string) {
  localStorage.setItem(TOKEN_KEY, token);
  localStorage.setItem(EMAIL_KEY, email);
}

export function clearSession() {
  localStorage.removeItem(TOKEN_KEY);
  localStorage.removeItem(EMAIL_KEY);
}

export class ApiError extends Error {
  constructor(message: string, public status: number) {
    super(message);
  }
}

export async function api<T>(
  path: string,
  options: { method?: string; body?: unknown } = {},
): Promise<T> {
  const headers: Record<string, string> = {};
  const token = getToken();
  if (token) headers["Authorization"] = `Bearer ${token}`;
  if (options.body !== undefined) headers["Content-Type"] = "application/json";

  const res = await fetch(`/api${path}`, {
    method: options.method ?? "GET",
    headers,
    body: options.body !== undefined ? JSON.stringify(options.body) : undefined,
    cache: "no-store",
  });

  if (res.status === 401 && token) {
    clearSession();
    window.location.href = "/login";
  }
  if (!res.ok) {
    let message = `${res.status} ${res.statusText}`;
    try {
      const data = await res.json();
      if (data?.error) message = data.error;
    } catch {
      /* not JSON */
    }
    throw new ApiError(message, res.status);
  }
  if (res.status === 204) return undefined as T;
  return (await res.json()) as T;
}

export function formatBytes(bytes: number): string {
  if (!bytes) return "0 B";
  const units = ["B", "KiB", "MiB", "GiB", "TiB"];
  const i = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
  return `${(bytes / 1024 ** i).toFixed(i === 0 ? 0 : 1)} ${units[i]}`;
}

export type RegistrarInfo = {
  provider: "local" | "namecheap";
  sandbox: boolean;
  charges: boolean;
  local_suffix: string | null;
  public_ip: string | null;
};

export type Availability = {
  name: string;
  available: boolean;
  premium: boolean;
  price: number | null;
  currency: string | null;
  reason: string | null;
};

export type Domain = {
  id: string;
  name: string;
  provider: "local" | "namecheap" | "external";
  status: "pending" | "registered" | "failed";
  years: number;
  registered_at: string | null;
  expires_at: string | null;
  error: string | null;
  created_at: string;
};

export type Website = {
  id: string;
  server_id: string;
  server_name: string;
  domain_id: string;
  domain: string;
  domain_provider: string;
  domain_status: string;
  stack: "static" | "app";
  port: number;
  status: string;
  error: string | null;
  failed_step: string | null;
  dns_note: string | null;
  url: string;
  created_at: string;
};

/** Ordered setup steps, as reported in Website.status. */
export const SETUP_STEPS: { id: string; label: string }[] = [
  { id: "registering_domain", label: "Register domain" },
  { id: "installing_webserver", label: "Install web server" },
  { id: "deploying_content", label: "Deploy starter page" },
  { id: "configuring_dns", label: "Configure DNS" },
  { id: "configuring_proxy", label: "Configure proxy & HTTPS" },
  { id: "live", label: "Live" },
];

export function formatPrice(a: Availability): string {
  if (a.price === null) return "";
  if (a.price === 0) return "free";
  return `${a.price.toFixed(2)} ${a.currency ?? "USD"}/yr`;
}

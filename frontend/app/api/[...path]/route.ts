import type { NextRequest } from "next/server";

// Server-side proxy: the browser only talks to Next.js, which forwards
// /api/* to the Rust backend over the internal Docker network.
export const dynamic = "force-dynamic";

const BACKEND_URL = process.env.BACKEND_URL ?? "http://localhost:8080";

async function proxy(req: NextRequest): Promise<Response> {
  const target = `${BACKEND_URL}${req.nextUrl.pathname}${req.nextUrl.search}`;

  const headers = new Headers();
  for (const name of ["authorization", "content-type", "accept"]) {
    const value = req.headers.get(name);
    if (value) headers.set(name, value);
  }

  const init: RequestInit = { method: req.method, headers, cache: "no-store" };
  if (req.method !== "GET" && req.method !== "HEAD") {
    init.body = await req.arrayBuffer();
  }

  try {
    const res = await fetch(target, init);
    const out = new Headers();
    const type = res.headers.get("content-type");
    if (type) out.set("content-type", type);
    return new Response(res.body, { status: res.status, headers: out });
  } catch (err) {
    console.error("backend proxy error:", err);
    return Response.json({ error: "backend unreachable" }, { status: 502 });
  }
}

export const GET = proxy;
export const POST = proxy;
export const PUT = proxy;
export const PATCH = proxy;
export const DELETE = proxy;

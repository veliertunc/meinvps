"use client";

import Link from "next/link";
import { usePathname } from "next/navigation";
import { useEffect, useState } from "react";
import { clearSession, getEmail } from "@/lib/api";

const NAV = [
  { href: "/", label: "Servers" },
  { href: "/domains", label: "Domains" },
  { href: "/websites", label: "Websites" },
];

export default function TopBar() {
  const pathname = usePathname();
  const [email, setEmail] = useState<string | null>(null);
  useEffect(() => setEmail(getEmail()), []);

  const active = (href: string) =>
    href === "/" ? pathname === "/" || pathname.startsWith("/servers") : pathname.startsWith(href);

  return (
    <header className="topbar">
      <div className="row" style={{ gap: 24 }}>
        <Link href="/" className="brand">
          mein<span>vps</span>
        </Link>
        <nav className="nav">
          {NAV.map((n) => (
            <Link key={n.href} href={n.href} className={active(n.href) ? "active" : undefined}>
              {n.label}
            </Link>
          ))}
        </nav>
      </div>
      <div className="row">
        <span className="muted">{email}</span>
        <button
          className="small"
          onClick={() => {
            clearSession();
            window.location.href = "/login";
          }}
        >
          Sign out
        </button>
      </div>
    </header>
  );
}

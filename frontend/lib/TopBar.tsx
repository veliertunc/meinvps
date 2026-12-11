"use client";

import Link from "next/link";
import { useEffect, useState } from "react";
import { clearSession, getEmail } from "@/lib/api";

export default function TopBar() {
  const [email, setEmail] = useState<string | null>(null);
  useEffect(() => setEmail(getEmail()), []);

  return (
    <header className="topbar">
      <Link href="/" className="brand">
        mein<span>vps</span>
      </Link>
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

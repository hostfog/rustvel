import { Navigate, Route, Routes } from "react-router-dom";

import { useMe } from "@/lib/auth";
import Dashboard from "@/pages/dashboard";
import Login from "@/pages/login";
import Register from "@/pages/register";

/**
 * The pages of the app. The server has to know each path too (routes/web.rs lists them), so that opening or
 * reloading one sends the browser to this app; add a line there when you add one here.
 */
export function Router() {
  const { data, isPending } = useMe();
  if (isPending) return <p className="p-8 text-sm text-muted-foreground">Loading…</p>;
  const user = data?.user ?? null;

  return (
    <Routes>
      <Route path="/" element={<Navigate to={user ? "/dashboard" : "/login"} replace />} />
      <Route path="/login" element={user ? <Navigate to="/dashboard" replace /> : <Login />} />
      <Route path="/register" element={user ? <Navigate to="/dashboard" replace /> : <Register />} />
      <Route path="/dashboard" element={user ? <Dashboard user={user} /> : <Navigate to="/login" replace />} />
      <Route path="*" element={<p className="p-8">Page not found.</p>} />
    </Routes>
  );
}

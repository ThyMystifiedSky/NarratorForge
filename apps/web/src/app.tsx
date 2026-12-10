import { useQuery, useQueryClient } from "@tanstack/react-query";
import { AudioWaveform, Menu, Moon, Sun, X } from "lucide-react";
import { useEffect, useState, type FormEvent } from "react";
import { NavLink, Route, Routes, useLocation } from "react-router";

import { Button } from "@/components/ui/button";
import { Field, Input } from "@/components/ui/field";
import { Badge, Card, ErrorNote, PageHeader } from "@/components/ui/layout";
import { api, ApiError } from "@/lib/api";
import { useLiveEvents } from "@/lib/live";
import { applyTheme, useTheme } from "@/lib/theme";
import { cn } from "@/lib/utils";
import { navigation, type NavItem } from "@/navigation";
import AlignmentPage from "@/pages/alignment";
import CharactersPage from "@/pages/characters";
import DashboardPage from "@/pages/dashboard";
import DatasetsPage from "@/pages/datasets";
import HardwarePage from "@/pages/hardware";
import JobsPage from "@/pages/jobs";
import LibraryPage from "@/pages/library";
import ModelsPage from "@/pages/models";
import ProductionPage from "@/pages/production";
import QualityPage from "@/pages/quality";
import SeriesPage from "@/pages/series";
import SettingsPage from "@/pages/settings";
import SpeechPage from "@/pages/speech";
import TrainingPage from "@/pages/training";

const pages: Record<string, () => React.JSX.Element> = {
  "/": DashboardPage,
  "/library": LibraryPage,
  "/series": SeriesPage,
  "/characters": CharactersPage,
  "/datasets": DatasetsPage,
  "/training": TrainingPage,
  "/production": ProductionPage,
  "/quality": QualityPage,
  "/alignment": AlignmentPage,
  "/models": ModelsPage,
  "/speech": SpeechPage,
  "/jobs": JobsPage,
  "/hardware": HardwarePage,
  "/settings": SettingsPage,
};

function Planned({ item }: { item: NavItem }) {
  return (
    <>
      <PageHeader
        title={item.label}
        description={item.planned?.summary ?? ""}
        actions={<Badge tone="warning">Not built yet</Badge>}
      />
      <Card>
        <p className="text-sm text-muted-foreground">
          This is planned for phase {item.planned?.phase} of the roadmap. There is nothing to use
          here yet.
        </p>
      </Card>
    </>
  );
}

function Sidebar({ onNavigate }: { onNavigate: () => void }) {
  return (
    <nav aria-label="Main" className="flex-1 overflow-y-auto px-3 pb-4">
      <ul className="space-y-0.5">
        {navigation.map((item) => (
          <li key={item.path}>
            <NavLink
              to={item.path}
              end={item.path === "/"}
              onClick={onNavigate}
              className={({ isActive }) =>
                cn(
                  "flex items-center gap-3 rounded-lg px-3 py-2 text-sm",
                  isActive ? "bg-primary/15 font-medium text-primary" : "hover:bg-muted",
                  item.planned && !isActive && "text-muted-foreground",
                )
              }
            >
              <item.icon className="size-4 shrink-0" aria-hidden />
              <span className="flex-1">{item.label}</span>
              {item.planned && <span className="text-[10px] uppercase">soon</span>}
            </NavLink>
          </li>
        ))}
      </ul>
    </nav>
  );
}

function SignIn() {
  const client = useQueryClient();
  const [token, setToken] = useState("");
  const [error, setError] = useState<Error | null>(null);
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    try {
      await api.login(token);
      await client.resetQueries();
    } catch (cause) {
      setError(cause as Error);
    }
  };
  return (
    <main className="grid min-h-screen place-items-center p-4">
      <Card title="Sign in to NarratorForge" className="w-full max-w-sm">
        <form className="space-y-4" onSubmit={(e) => void submit(e)}>
          <Field label="API token" hint="The value of NARRATORFORGE_API_TOKEN on the server.">
            {(a11y) => (
              <Input type="password" autoComplete="off" value={token} onChange={(e) => setToken(e.target.value)} {...a11y} />
            )}
          </Field>
          <ErrorNote error={error} />
          <Button type="submit">Sign in</Button>
        </form>
      </Card>
    </main>
  );
}

function Shell() {
  const [menuOpen, setMenuOpen] = useState(false);
  const setTheme = useTheme((state) => state.setTheme);
  const connected = useLiveEvents();
  const location = useLocation();

  useEffect(() => {
    const label = navigation.find((n) => n.path === location.pathname)?.label;
    document.title = label ? `${label} · NarratorForge` : "NarratorForge";
  }, [location.pathname]);

  const dark = typeof document !== "undefined" && document.documentElement.classList.contains("dark");

  return (
    <div className="min-h-screen lg:pl-60">
      <a href="#content" className="sr-only focus:not-sr-only focus:fixed focus:top-2 focus:left-2 focus:z-50 focus:bg-card focus:p-2">
        Skip to content
      </a>
      <aside
        className={cn(
          "fixed inset-y-0 left-0 z-40 w-60 flex-col border-r border-border bg-card lg:flex",
          menuOpen ? "flex" : "hidden",
        )}
      >
        <div className="flex items-center gap-2 px-5 py-4">
          <AudioWaveform className="size-5 text-primary" aria-hidden />
          <span className="flex-1 font-semibold tracking-tight">NarratorForge</span>
          <Button variant="ghost" size="icon" className="lg:hidden" aria-label="Close menu" onClick={() => setMenuOpen(false)}>
            <X />
          </Button>
        </div>
        <Sidebar onNavigate={() => setMenuOpen(false)} />
      </aside>
      <div className="flex items-center justify-between gap-2 px-4 pt-3 lg:px-8">
        <Button variant="ghost" size="icon" className="lg:hidden" aria-label="Open menu" onClick={() => setMenuOpen(true)}>
          <Menu />
        </Button>
        <span role="status" className="ml-auto text-xs text-warning">
          {connected ? "" : "Live updates disconnected; reconnecting…"}
        </span>
        <Button
          variant="ghost"
          size="icon"
          aria-label={`Switch to ${dark ? "light" : "dark"} theme`}
          onClick={() => setTheme(dark ? "light" : "dark")}
        >
          {dark ? <Sun /> : <Moon />}
        </Button>
      </div>
      <main id="content" className="mx-auto max-w-7xl px-4 pt-2 pb-10 lg:px-8">
        <Routes>
          {navigation.map((item) => {
            const Page = pages[item.path];
            return <Route key={item.path} path={item.path} element={Page ? <Page /> : <Planned item={item} />} />;
          })}
          <Route path="*" element={<PageHeader title="Page not found" description="Check the address." />} />
        </Routes>
      </main>
    </div>
  );
}

export function App() {
  const theme = useTheme((state) => state.theme);
  const [, setApplied] = useState(0);
  useEffect(() => {
    const apply = () => {
      applyTheme(theme);
      setApplied((n) => n + 1);
    };
    apply();
    const media = window.matchMedia?.("(prefers-color-scheme: dark)");
    media?.addEventListener("change", apply);
    return () => media?.removeEventListener("change", apply);
  }, [theme]);

  // A single probe decides whether the server wants a token.
  const probe = useQuery({ queryKey: ["dashboard"], queryFn: api.dashboard });
  const unauthorized = probe.error instanceof ApiError && probe.error.status === 401;
  return unauthorized ? <SignIn /> : <Shell />;
}

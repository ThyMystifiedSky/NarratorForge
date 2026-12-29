import { useQuery } from "@tanstack/react-query";
import { ArrowRight, CheckCircle2, Circle } from "lucide-react";
import { Link } from "react-router";

import { Badge, Card } from "@/components/ui/layout";
import { api, type Dashboard, type ProductionSummary } from "@/lib/api";

const active = (status: string | undefined) => status === "queued" || status === "running";

/** What one audiobook needs next, in words, and where to do it. */
export function nextFor(summary: ProductionSummary): { text: string; to: string; tone: "primary" | "warning" | "success" | "danger" } {
  const { counts, render_job: render, export_job: exported, production } = summary;
  const review = `/quality?production=${production.id}`;
  if (active(render?.status)) return { text: render?.message ?? "Generating", to: "/production", tone: "primary" };
  if (counts.failed > 0) return { text: `${counts.failed} passages failed; generate them again`, to: "/production", tone: "danger" };
  if (counts.pending > 0) return { text: `${counts.pending} passages not generated yet`, to: "/production", tone: "warning" };
  if (counts.needs_review > 0) return { text: `${counts.needs_review} passages to review`, to: review, tone: "warning" };
  if (active(exported?.status)) return { text: "Exporting", to: "/production", tone: "primary" };
  if (!exported || exported.status !== "succeeded") return { text: "Ready to export", to: "/production", tone: "warning" };
  return { text: "Exported. Listen, and check names that sound wrong", to: `${review}&tab=names`, tone: "success" };
}

function Step({ done, to, title, detail }: { done: boolean; to: string; title: string; detail: string }) {
  return (
    <li className="flex items-start gap-3 py-2">
      {done ? <CheckCircle2 className="mt-0.5 size-4 shrink-0 text-success" aria-label="Done" /> : <Circle className="mt-0.5 size-4 shrink-0 text-muted-foreground" aria-label="To do" />}
      <span className="flex-1">
        <Link to={to} className={done ? "text-muted-foreground" : "font-medium text-primary underline-offset-2 hover:underline"}>
          {title}
        </Link>
        <span className="block text-xs text-muted-foreground">{detail}</span>
      </span>
    </li>
  );
}

/** The path from a fresh install to a finished audiobook, with what is done ticked off. */
export function NextSteps({ dashboard }: { dashboard: Dashboard }) {
  const productions = useQuery({ queryKey: ["productions"], queryFn: api.productions });
  const list = productions.data ?? [];
  const installed = (id: string) => dashboard.models.some((m) => m.spec.id.includes(id) && m.installed);
  const speech = dashboard.models.some((m) => !m.spec.id.includes("whisper") && m.installed);
  const steps = [
    { done: speech, to: "/models", title: "Download the speech model", detail: "VoxCPM2, about 5 GB, in the model manager." },
    {
      done: installed("whisper"),
      to: "/models",
      title: "Download the checking model",
      detail: "Whisper large-v3, about 3 GB. It hears every passage so mistakes are caught.",
    },
    {
      done: dashboard.library.books > 0,
      to: "/library",
      title: "Import an ebook",
      detail: "Add the folder your books are in, then import the EPUB or text file.",
    },
    {
      done: list.length > 0,
      to: "/production",
      title: "Make an audiobook",
      detail: "Choose the ebook and a voice in the production studio. Try one short chapter first.",
    },
    {
      done: list.some((p) => p.counts.total > 0 && p.counts.needs_review === 0 && p.counts.pending === 0),
      to: "/quality",
      title: "Review it",
      detail: "Settle flagged passages and fix names the voice says wrong.",
    },
  ];
  const finished = steps.every((s) => s.done);

  return (
    <div className="grid gap-4 xl:grid-cols-2">
      {!finished && (
        <Card title="Getting started">
          <ol className="divide-y divide-border text-sm">
            {steps.map((step) => (
              <Step key={step.title} {...step} />
            ))}
          </ol>
          <p className="mt-3 text-xs text-muted-foreground">
            Want a narrator’s own voice? Record their consent in <Link className="text-primary underline" to="/narrators">Narrators</Link>,
            build a dataset from their audiobooks in <Link className="text-primary underline" to="/datasets">Datasets</Link>, then
            train it in the <Link className="text-primary underline" to="/training">Training studio</Link>.
          </p>
        </Card>
      )}
      {list.length > 0 && (
        <Card title="Your audiobooks">
          <ul className="divide-y divide-border text-sm">
            {list.map((summary) => {
              const next = nextFor(summary);
              return (
                <li key={summary.production.id} className="flex flex-wrap items-center gap-2 py-2">
                  <span className="min-w-0 flex-1 truncate font-medium" title={summary.production.title}>
                    {summary.production.title}
                  </span>
                  <Badge tone={next.tone}>{next.text}</Badge>
                  <Link to={next.to} className="text-primary" aria-label={`Open ${summary.production.title}: ${next.text}`}>
                    <ArrowRight className="size-4" aria-hidden />
                  </Link>
                </li>
              );
            })}
          </ul>
        </Card>
      )}
    </div>
  );
}

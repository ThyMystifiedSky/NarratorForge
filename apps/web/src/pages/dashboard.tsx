import { useQuery } from "@tanstack/react-query";
import { Link } from "react-router";

import { GpuCard } from "@/components/gpu-card";
import { JobList } from "@/components/job-list";
import { Card, ErrorNote, Loading, PageHeader, Stat } from "@/components/ui/layout";
import { api } from "@/lib/api";
import { formatDuration, formatMib } from "@/lib/utils";

export default function DashboardPage() {
  const dashboard = useQuery({ queryKey: ["dashboard"], queryFn: api.dashboard });
  const system = useQuery({ queryKey: ["system"], queryFn: api.system });
  const datasets = useQuery({ queryKey: ["datasets"], queryFn: api.datasets });
  const trainingSecs = datasets.data?.reduce((total, d) => total + d.included_secs, 0) ?? 0;
  const data = dashboard.data;
  const model = data?.models[0];
  const host = system.data?.host;

  return (
    <>
      <PageHeader title="Dashboard" description="What NarratorForge is doing on this machine." />
      <ErrorNote error={dashboard.error} />
      {!data && !dashboard.error && <Loading />}
      {data && (
        <div className="space-y-4">
          <div className="grid gap-4 sm:grid-cols-2 xl:grid-cols-3">
            <Stat
              label="Audiobooks"
              value={String(data.library.recordings)}
              detail={`${formatDuration(data.library.total_duration_secs)} of narration`}
            />
            <Stat label="Ebooks" value={String(data.library.books)} />
            <Stat
              label="Datasets"
              value={datasets.data ? String(datasets.data.length) : "–"}
              detail={`${formatDuration(trainingSecs)} of training audio`}
            />
            <Stat
              label="Generated clips"
              value={String(data.generations.count)}
              detail={`${formatDuration(data.generations.total_duration_secs)} of audio`}
            />
            <Stat
              label="Active jobs"
              value={String(data.job_counts.running + data.job_counts.queued)}
              detail={`${data.job_counts.failed} failed · ${data.job_counts.interrupted} interrupted`}
            />
            <Stat
              label="Speech model"
              value={model?.installed ? "Installed" : "Not installed"}
              detail={
                model?.installed
                  ? `${model.spec.display_name} · ${model.verified ? "verified" : "not yet verified"}`
                  : "Download it in the model manager"
              }
            />
            <Stat
              label="Free disk"
              value={formatMib(host?.disk_free_mib)}
              detail={host?.disk_total_mib ? `of ${formatMib(host.disk_total_mib)}` : undefined}
            />
          </div>
          <div className="grid gap-4 xl:grid-cols-3">
            <Card
              title="Recent jobs"
              className="xl:col-span-2"
              actions={
                <Link to="/jobs" className="text-xs text-primary underline">
                  All jobs
                </Link>
              }
            >
              <JobList jobs={data.recent_jobs} />
            </Card>
            <GpuCard />
          </div>
          <Card title="Not available yet">
            <p className="text-sm text-muted-foreground">
              Training and production statistics will appear here once those features exist. Nothing
              on this page is sample data.
            </p>
          </Card>
        </div>
      )}
    </>
  );
}

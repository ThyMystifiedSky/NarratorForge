import { useQuery } from "@tanstack/react-query";

import { JobList } from "@/components/job-list";
import { Card, ErrorNote, Loading, PageHeader } from "@/components/ui/layout";
import { api } from "@/lib/api";

export default function JobsPage() {
  const jobs = useQuery({ queryKey: ["jobs"], queryFn: api.jobs, refetchInterval: 5000 });
  return (
    <>
      <PageHeader
        title="Job queue"
        description="Jobs persist across restarts. Interrupted jobs run again only when you retry them."
      />
      <Card>
        <ErrorNote error={jobs.error} />
        {jobs.data ? <JobList jobs={jobs.data} /> : !jobs.error && <Loading />}
      </Card>
    </>
  );
}

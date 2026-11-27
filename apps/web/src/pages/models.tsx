import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Download, Power, ShieldCheck } from "lucide-react";

import { JobList } from "@/components/job-list";
import { Button } from "@/components/ui/button";
import { Badge, Card, ErrorNote, Loading, PageHeader } from "@/components/ui/layout";
import { api } from "@/lib/api";
import { formatBytes, formatMib } from "@/lib/utils";

export default function ModelsPage() {
  const client = useQueryClient();
  const models = useQuery({ queryKey: ["models"], queryFn: api.models });
  const providers = useQuery({ queryKey: ["providers"], queryFn: api.providers, refetchInterval: 5000 });
  const jobs = useQuery({ queryKey: ["jobs"], queryFn: api.jobs });
  const refresh = () => client.invalidateQueries();
  const download = useMutation({ mutationFn: api.downloadModel, onSettled: refresh });
  const verify = useMutation({ mutationFn: api.verifyModel, onSettled: refresh });
  const unload = useMutation({ mutationFn: api.unload, onSettled: refresh });
  const modelJobs = (jobs.data ?? []).filter((j) => j.kind === "model_download" || j.kind === "model_verify");
  const busy = modelJobs.some((j) => j.status === "queued" || j.status === "running");

  return (
    <>
      <PageHeader title="Model manager" description="Pinned model revisions and inference providers." />
      <ErrorNote error={models.error ?? download.error ?? verify.error ?? unload.error} />
      {!models.data && !models.error && <Loading />}
      <div className="space-y-4">
        {models.data?.map((model) => {
          const size = model.spec.files.reduce((sum, file) => sum + file.size, 0);
          return (
            <Card key={model.spec.id}>
              <div className="flex flex-wrap items-start justify-between gap-3">
                <div className="min-w-0 space-y-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <h2 className="font-semibold">{model.spec.display_name}</h2>
                    <Badge tone={model.installed ? "success" : "neutral"}>
                      {model.installed ? "installed" : "not installed"}
                    </Badge>
                    {model.installed && (
                      <Badge tone={model.verified ? "success" : "warning"}>
                        {model.verified ? "checksums verified" : "unverified"}
                      </Badge>
                    )}
                  </div>
                  <p className="text-sm text-muted-foreground">
                    {model.spec.repo} @ {model.spec.revision.slice(0, 12)} · {formatBytes(size)} ·{" "}
                    {model.spec.sample_rate / 1000} kHz · weights {model.spec.weights_license} ·
                    unquantized
                  </p>
                  {model.path && (
                    <p className="break-all text-xs text-muted-foreground">
                      {model.source === "hugging_face_cache" ? "Reusing your Hugging Face cache: " : ""}
                      {model.path}
                    </p>
                  )}
                </div>
                {model.installed ? (
                  <Button variant="outline" disabled={busy} onClick={() => verify.mutate(model.spec.id)}>
                    <ShieldCheck /> Verify
                  </Button>
                ) : (
                  <Button disabled={busy} onClick={() => download.mutate(model.spec.id)}>
                    <Download /> Download {formatBytes(size)}
                  </Button>
                )}
              </div>
            </Card>
          );
        })}
        {providers.data?.map((provider) => (
          <Card
            key={provider.id}
            title={provider.display_name}
            actions={
              provider.loaded && (
                <Button variant="outline" size="sm" onClick={() => unload.mutate()}>
                  <Power /> Unload
                </Button>
              )
            }
          >
            <div className="flex flex-wrap gap-2">
              <Badge tone={provider.available ? "success" : "danger"}>
                {provider.available ? "environment ready" : "environment missing"}
              </Badge>
              <Badge tone={provider.loaded ? "primary" : "neutral"}>
                {provider.loaded ? "model in VRAM" : "not loaded"}
              </Badge>
              <Badge>needs about {formatMib(provider.estimated_vram_mib)} VRAM</Badge>
            </div>
            {provider.unavailable_reason && (
              <p className="mt-2 text-sm text-warning">{provider.unavailable_reason}</p>
            )}
            <ul className="mt-3 flex flex-wrap gap-x-4 gap-y-1 text-sm">
              {Object.entries(provider.capabilities).map(([name, supported]) => (
                <li key={name} className={supported ? "" : "text-muted-foreground line-through"}>
                  {name.replaceAll("_", " ")}
                  <span className="sr-only">{supported ? " supported" : " not supported yet"}</span>
                </li>
              ))}
            </ul>
          </Card>
        ))}
        <Card title="Model jobs">
          <JobList jobs={modelJobs.slice(0, 8)} />
        </Card>
      </div>
    </>
  );
}

import { useQuery } from "@tanstack/react-query";

import { GpuCard } from "@/components/gpu-card";
import { GpuNodes } from "@/components/gpu-nodes";
import { Card, ErrorNote, Loading, Meter, PageHeader } from "@/components/ui/layout";
import { api } from "@/lib/api";
import { formatMib } from "@/lib/utils";

export default function HardwarePage() {
  const system = useQuery({ queryKey: ["system"], queryFn: api.system, refetchInterval: 15000 });
  const gpus = useQuery({ queryKey: ["gpus"], queryFn: api.gpus });
  const host = system.data?.host;

  return (
    <>
      <PageHeader title="Hardware" description="Live readings from this machine, and the computers that lend it their GPU." />
      <ErrorNote error={system.error} />
      <div className="grid gap-4 xl:grid-cols-2">
        <GpuCard />
        <Card title="Host">
          {!host && !system.error && <Loading />}
          {host && (
            <div className="space-y-3 text-sm">
              <p>
                {host.cpu} · {host.logical_cpus} threads
              </p>
              <p className="text-muted-foreground">
                {host.os}
                {gpus.data?.driver_version &&
                  ` · NVIDIA driver ${gpus.data.driver_version} · CUDA ${gpus.data.cuda_driver_version}`}
              </p>
              <div>
                <p className="mb-1 text-xs">
                  Memory {formatMib(host.memory_used_mib)} / {formatMib(host.memory_total_mib)}
                </p>
                <Meter label="System memory in use" value={host.memory_used_mib} max={host.memory_total_mib} />
              </div>
              {host.disk_total_mib !== null && host.disk_free_mib !== null && (
                <div>
                  <p className="mb-1 text-xs">
                    Data volume: {formatMib(host.disk_free_mib)} free of {formatMib(host.disk_total_mib)}
                  </p>
                  <Meter
                    label="Disk space in use"
                    value={host.disk_total_mib - host.disk_free_mib}
                    max={host.disk_total_mib}
                  />
                </div>
              )}
            </div>
          )}
        </Card>
        <div className="xl:col-span-2">
          <GpuNodes />
        </div>
        <Card title="Tools" className="xl:col-span-2">
          <div className="overflow-x-auto">
            <table className="w-full text-left text-sm">
              <thead className="text-xs text-muted-foreground">
                <tr>
                  <th className="py-1 pr-4 font-medium">Tool</th>
                  <th className="py-1 pr-4 font-medium">Version</th>
                  <th className="py-1 font-medium">Location</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-border">
                {system.data?.tools.map((tool) => (
                  <tr key={tool.name}>
                    <td className="py-2 pr-4 font-medium">{tool.name}</td>
                    <td className="py-2 pr-4">
                      {tool.path ? (tool.version ?? "version unknown") : <span className="text-warning">not found</span>}
                    </td>
                    <td className="break-all py-2 text-xs text-muted-foreground">{tool.path}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </Card>
      </div>
    </>
  );
}

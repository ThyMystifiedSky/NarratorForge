import { useQuery } from "@tanstack/react-query";

import { Card, ErrorNote, Loading, Meter } from "@/components/ui/layout";
import { api, type Gpu } from "@/lib/api";
import { formatMib } from "@/lib/utils";

function GpuDetails({ gpu }: { gpu: Gpu }) {
  const readings = [
    gpu.temperature_c !== null && `${gpu.temperature_c} °C`,
    gpu.power_watts !== null &&
      `${Math.round(gpu.power_watts)} W${gpu.power_limit_watts ? ` / ${Math.round(gpu.power_limit_watts)} W` : ""}`,
    gpu.compute_capability && `CUDA capability ${gpu.compute_capability}`,
  ].filter(Boolean);
  return (
    <div className="space-y-3">
      <p className="text-sm font-medium">{gpu.name}</p>
      <div>
        <div className="mb-1 flex justify-between text-xs">
          <span>VRAM (all applications)</span>
          <span className="tabular-nums text-muted-foreground">
            {formatMib(gpu.memory_used_mib)} / {formatMib(gpu.memory_total_mib)}
          </span>
        </div>
        <Meter label="VRAM in use" value={gpu.memory_used_mib} max={gpu.memory_total_mib} />
      </div>
      <div>
        <div className="mb-1 flex justify-between text-xs">
          <span>GPU utilization</span>
          <span className="tabular-nums text-muted-foreground">
            {gpu.gpu_utilization_percent ?? "–"}%
          </span>
        </div>
        <Meter label="GPU utilization" value={gpu.gpu_utilization_percent ?? 0} max={100} />
      </div>
      <p className="text-xs text-muted-foreground">{readings.join(" · ")}</p>
    </div>
  );
}

export function GpuCard({ className }: { className?: string }) {
  const { data, error } = useQuery({ queryKey: ["gpus"], queryFn: api.gpus, refetchInterval: 2000 });
  return (
    <Card title="GPU" className={className}>
      <ErrorNote error={error} />
      {!data && !error && <Loading />}
      {data && !data.available && (
        <p className="text-sm text-muted-foreground">No NVIDIA GPU detected. {data.error}</p>
      )}
      <div className="space-y-5">
        {data?.gpus.map((gpu) => (
          <GpuDetails key={gpu.index} gpu={gpu} />
        ))}
      </div>
    </Card>
  );
}

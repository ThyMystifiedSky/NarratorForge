import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Download, Play, Trash2 } from "lucide-react";
import { useState } from "react";
import { Link } from "react-router";

import { JobList } from "@/components/job-list";
import { Button } from "@/components/ui/button";
import { Field, Input, Select } from "@/components/ui/field";
import { Badge, Card, Empty, ErrorNote, Loading, PageHeader } from "@/components/ui/layout";
import { api, type Dataset, type Sample, type SampleFilter } from "@/lib/api";
import { formatDuration, formatTime } from "@/lib/utils";

const PAGE = 50;

const rejectionLabels: Record<string, string> = {
  low_confidence: "text and audio differ",
  uncertain_boundary: "no clean place to cut",
  too_short: "too short",
  too_long: "too long",
};

function NewDataset() {
  const client = useQueryClient();
  const recordings = useQuery({ queryKey: ["library", "recordings"], queryFn: api.recordings });
  const [name, setName] = useState("");
  const [chosen, setChosen] = useState<string[]>([]);
  const create = useMutation({
    mutationFn: () => api.createDataset({ name, recording_ids: chosen }),
    onSuccess: () => {
      setName("");
      setChosen([]);
      void client.invalidateQueries({ queryKey: ["jobs"] });
    },
  });
  const usable = recordings.data?.filter((r) => r.book_id && r.transcribed) ?? [];

  if (recordings.data && usable.length === 0) {
    return (
      <p className="text-sm text-muted-foreground">
        A dataset needs an audiobook with a linked ebook and a finished transcript. Set that up in
        the <Link to="/library" className="underline">audiobook library</Link>.
      </p>
    );
  }
  return (
    <form
      className="space-y-3"
      onSubmit={(event) => {
        event.preventDefault();
        create.mutate();
      }}
    >
      <Field label="Name">
        {(a11y) => <Input {...a11y} value={name} onChange={(e) => setName(e.target.value)} maxLength={200} />}
      </Field>
      <fieldset className="space-y-1">
        <legend className="text-sm font-medium">Audiobooks</legend>
        {usable.map((recording) => (
          <label key={recording.id} className="flex items-center gap-2 text-sm">
            <input
              type="checkbox"
              checked={chosen.includes(recording.id)}
              onChange={(e) =>
                setChosen((now) =>
                  e.target.checked ? [...now, recording.id] : now.filter((id) => id !== recording.id),
                )
              }
            />
            {recording.title} ({formatDuration(recording.duration_secs)})
          </label>
        ))}
      </fieldset>
      <ErrorNote error={create.error ?? recordings.error} />
      <Button type="submit" disabled={!name.trim() || chosen.length === 0 || create.isPending}>
        Build dataset
      </Button>
    </form>
  );
}

function SampleRow({ sample }: { sample: Sample }) {
  const client = useQueryClient();
  const [playing, setPlaying] = useState(false);
  const [text, setText] = useState(sample.corrected ?? sample.text);
  const review = useMutation({
    mutationFn: (change: { included?: boolean; corrected?: string }) =>
      api.reviewSample(sample.id, change),
    onSettled: () => client.invalidateQueries({ queryKey: ["datasets"] }),
  });
  const changed = text !== (sample.corrected ?? sample.text);

  return (
    <li className="space-y-1.5 py-3">
      <div className="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
        <label className="flex items-center gap-1.5 text-sm text-foreground">
          <input
            type="checkbox"
            checked={sample.included}
            onChange={(e) => review.mutate({ included: e.target.checked })}
          />
          Include
        </label>
        <span>
          chapter {sample.chapter + 1} · {formatDuration(sample.end_secs - sample.start_secs)} ·{" "}
          {Math.round(sample.confidence * 100)}% match
        </span>
        {sample.split === "validation" && <Badge tone="primary">validation</Badge>}
        {sample.rejection && <Badge tone="warning">{rejectionLabels[sample.rejection] ?? sample.rejection}</Badge>}
        {sample.corrected !== null && <Badge>corrected</Badge>}
      </div>
      <div className="flex gap-2">
        <textarea
          aria-label={`Text of sample ${sample.position + 1}`}
          className="min-h-9 flex-1 rounded-lg border border-border bg-background px-3 py-1.5 text-sm"
          rows={Math.min(4, Math.ceil(text.length / 80) || 1)}
          value={text}
          onChange={(e) => setText(e.target.value)}
        />
        {changed && (
          <Button size="sm" onClick={() => review.mutate({ corrected: text === sample.text ? "" : text })}>
            Save
          </Button>
        )}
      </div>
      {sample.differences.length > 0 && (
        <p className="text-xs text-muted-foreground">
          Differences:{" "}
          {sample.differences
            .map((d) => `book “${d.written || "—"}”, heard “${d.heard || "—"}”`)
            .join("; ")}
        </p>
      )}
      <ErrorNote error={review.error} />
      {playing ? (
        // Training clips are cut on demand, so nothing is fetched until asked.
        // eslint-disable-next-line jsx-a11y/media-has-caption -- the text is shown above
        <audio controls autoPlay src={api.sampleAudioUrl(sample.id)} className="h-9 w-full" />
      ) : (
        <Button variant="outline" size="sm" onClick={() => setPlaying(true)}>
          <Play /> Listen
        </Button>
      )}
    </li>
  );
}

function DatasetDetail({ dataset }: { dataset: Dataset }) {
  const client = useQueryClient();
  const [filter, setFilter] = useState<SampleFilter>("all");
  const [offset, setOffset] = useState(0);
  const samples = useQuery({
    queryKey: ["datasets", dataset.id, "samples", filter, offset],
    queryFn: () => api.samples(dataset.id, filter, offset, PAGE),
  });
  const exportJob = useMutation({
    mutationFn: () => api.exportDataset(dataset.id),
    onSuccess: () => client.invalidateQueries({ queryKey: ["jobs"] }),
  });
  const remove = useMutation({
    mutationFn: () => api.deleteDataset(dataset.id),
    onSettled: () => client.invalidateQueries({ queryKey: ["datasets"] }),
  });

  return (
    <Card
      title={dataset.name}
      actions={
        <div className="flex gap-2">
          <Button size="sm" disabled={exportJob.isPending || dataset.included === 0} onClick={() => exportJob.mutate()}>
            <Download /> Export
          </Button>
          <Button
            variant="ghost"
            size="icon"
            aria-label={`Delete dataset ${dataset.name}`}
            onClick={() => {
              if (window.confirm(`Delete "${dataset.name}" and its export? Your audiobooks stay.`)) {
                remove.mutate();
              }
            }}
          >
            <Trash2 />
          </Button>
        </div>
      }
    >
      <p className="text-sm text-muted-foreground">
        {dataset.included} of {dataset.samples} samples included · {formatDuration(dataset.included_secs)}{" "}
        ({formatDuration(dataset.validation_secs)} held out) ·{" "}
        {dataset.exported_at ? `exported ${formatTime(dataset.exported_at)}` : "not exported"}
      </p>
      <ErrorNote error={exportJob.error ?? remove.error ?? samples.error} />
      <div className="mt-3 flex items-center gap-2">
        <Select
          className="w-40"
          aria-label="Show samples"
          value={filter}
          onChange={(e) => {
            setFilter(e.target.value as SampleFilter);
            setOffset(0);
          }}
        >
          <option value="all">All samples</option>
          <option value="excluded">Held back</option>
          <option value="included">Included</option>
        </Select>
        <Button variant="outline" size="sm" disabled={offset === 0} onClick={() => setOffset(offset - PAGE)}>
          Previous
        </Button>
        <Button
          variant="outline"
          size="sm"
          disabled={(samples.data?.length ?? 0) < PAGE}
          onClick={() => setOffset(offset + PAGE)}
        >
          Next
        </Button>
      </div>
      {!samples.data && !samples.error && <Loading />}
      {samples.data?.length === 0 && <Empty>No samples here.</Empty>}
      <ul className="divide-y divide-border">
        {samples.data?.map((sample) => (
          <SampleRow key={sample.id} sample={sample} />
        ))}
      </ul>
    </Card>
  );
}

export default function DatasetsPage() {
  const datasets = useQuery({ queryKey: ["datasets"], queryFn: api.datasets });
  const jobs = useQuery({ queryKey: ["jobs"], queryFn: api.jobs });
  const [selected, setSelected] = useState<string | null>(null);
  const current = datasets.data?.find((d) => d.id === selected) ?? datasets.data?.[0];
  const active = (jobs.data ?? []).filter(
    (j) => (j.kind === "dataset_build" || j.kind === "dataset_export") && j.status !== "succeeded",
  );

  return (
    <>
      <PageHeader
        title="Datasets"
        description="Training samples cut from your audiobooks, with the text from your ebooks."
      />
      <div className="grid gap-4 xl:grid-cols-5">
        <div className="space-y-4 xl:col-span-2">
          <Card title="New dataset">
            <NewDataset />
          </Card>
          <Card title="Datasets">
            <ErrorNote error={datasets.error} />
            {datasets.data?.length === 0 && <Empty>No datasets yet.</Empty>}
            <ul className="space-y-1">
              {datasets.data?.map((dataset) => (
                <li key={dataset.id}>
                  <Button
                    variant={current?.id === dataset.id ? "outline" : "ghost"}
                    className="w-full justify-between"
                    onClick={() => setSelected(dataset.id)}
                  >
                    <span className="truncate">{dataset.name}</span>
                    <span className="text-xs text-muted-foreground">
                      {formatDuration(dataset.included_secs)}
                    </span>
                  </Button>
                </li>
              ))}
            </ul>
          </Card>
          <Card title="In progress or unfinished">
            <JobList jobs={active.slice(0, 5)} empty="Nothing is waiting." />
          </Card>
        </div>
        <div className="xl:col-span-3">
          {current ? <DatasetDetail key={current.id} dataset={current} /> : null}
        </div>
      </div>
    </>
  );
}

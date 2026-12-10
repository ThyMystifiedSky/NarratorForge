import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Plus, ShieldCheck, ShieldOff, Trash2 } from "lucide-react";
import { useState, type FormEvent } from "react";
import { Link, useSearchParams } from "react-router";

import { Button } from "@/components/ui/button";
import { Field, Input, Textarea } from "@/components/ui/field";
import { Badge, Card, Empty, ErrorNote, Loading, PageHeader } from "@/components/ui/layout";
import { api, type Consent, type ConsentGrant, type NarratorDetail, type NarratorSummary } from "@/lib/api";
import { cn, formatDuration, formatTime, sameName } from "@/lib/utils";

const DEFAULT_SCOPE = "Adapting a speech model to this voice, on this computer, to narrate audiobooks.";

/** The local date as YYYY-MM-DD. */
function today(): string {
  const now = new Date();
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
}

function ConsentBadge({ consent }: { consent: Consent | null }) {
  return consent ? <Badge tone="success">Consent on record</Badge> : <Badge tone="warning">No consent</Badge>;
}

function NarratorList({
  narrators,
  selected,
  onSelect,
}: {
  narrators: NarratorSummary[];
  selected: string | undefined;
  onSelect: (narrator: NarratorSummary) => void;
}) {
  return (
    <ul className="space-y-1">
      {narrators.map((n) => (
        <li key={n.name}>
          <button
            type="button"
            onClick={() => onSelect(n)}
            aria-current={selected !== undefined && sameName(selected, n.name) ? "true" : undefined}
            className={cn(
              "w-full rounded-lg px-3 py-2 text-left",
              selected !== undefined && sameName(selected, n.name) ? "bg-primary/15" : "hover:bg-muted",
            )}
          >
            <div className="flex items-center justify-between gap-2">
              <span className="truncate text-sm font-medium">{n.name}</span>
              {n.profile ? <ConsentBadge consent={n.consent} /> : <Badge>No profile</Badge>}
            </div>
            <p className="mt-0.5 text-xs text-muted-foreground">
              {n.recordings} recording{n.recordings === 1 ? "" : "s"}
              {n.recorded_secs > 0 && ` · ${formatDuration(n.recorded_secs)}`} · {n.datasets} dataset
              {n.datasets === 1 ? "" : "s"} · {n.voices} trained voice{n.voices === 1 ? "" : "s"}
            </p>
          </button>
        </li>
      ))}
    </ul>
  );
}

function AddNarrator({ onCreated }: { onCreated: (name: string) => void }) {
  const client = useQueryClient();
  const [name, setName] = useState("");
  const create = useMutation({
    mutationFn: () => api.createNarrator(name),
    onSuccess: (narrator) => {
      setName("");
      void client.invalidateQueries({ queryKey: ["narrators"] });
      onCreated(narrator.name);
    },
  });
  return (
    <form
      className="mt-4 space-y-2 border-t border-border pt-4"
      onSubmit={(e) => {
        e.preventDefault();
        create.mutate();
      }}
    >
      <div className="flex gap-2">
        <Input
          aria-label="New narrator's name"
          placeholder="Add a narrator by name"
          value={name}
          maxLength={300}
          onChange={(e) => setName(e.target.value)}
        />
        <Button type="submit" variant="outline" disabled={!name.trim() || create.isPending}>
          <Plus /> Add
        </Button>
      </div>
      <ErrorNote error={create.error} />
    </form>
  );
}

function ConsentForm({ narrator }: { narrator: NarratorDetail }) {
  const client = useQueryClient();
  const [grant, setGrant] = useState<ConsentGrant>({
    granted_by: narrator.profile.name,
    granted_on: today(),
    scope: DEFAULT_SCOPE,
    evidence: "",
  });
  const [holds, setHolds] = useState(false);
  const record = useMutation({
    mutationFn: () => api.recordConsent(narrator.profile.id, grant),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: ["narrators"] });
    },
  });
  const set = (key: keyof ConsentGrant) => (e: { target: { value: string } }) =>
    setGrant((now) => ({ ...now, [key]: e.target.value }));
  const ready = holds && grant.granted_by.trim() && grant.granted_on && grant.scope.trim() && grant.evidence.trim();
  const submit = (e: FormEvent) => {
    e.preventDefault();
    record.mutate();
  };

  return (
    <form className="space-y-3" onSubmit={submit}>
      <p className="text-sm text-muted-foreground">
        A model is only adapted to a voice whose narrator agreed to it. Training this voice is refused until
        consent is recorded here.
      </p>
      <div className="grid gap-3 sm:grid-cols-2">
        <Field label="Given by" hint="The narrator, or whoever holds the rights to their voice.">
          {(a11y) => <Input {...a11y} value={grant.granted_by} maxLength={300} onChange={set("granted_by")} />}
        </Field>
        <Field label="Date given">
          {(a11y) => <Input {...a11y} type="date" max={today()} value={grant.granted_on} onChange={set("granted_on")} />}
        </Field>
      </div>
      <Field label="What was agreed to">
        {(a11y) => <Textarea {...a11y} rows={2} maxLength={2000} value={grant.scope} onChange={set("scope")} />}
      </Field>
      <Field label="Where the written consent is kept" hint="For example: signed letter in the contracts folder.">
        {(a11y) => <Input {...a11y} maxLength={2000} value={grant.evidence} onChange={set("evidence")} />}
      </Field>
      <label className="flex items-start gap-2 text-sm">
        <input type="checkbox" className="mt-1" checked={holds} onChange={(e) => setHolds(e.target.checked)} />
        I hold this consent in writing and it covers what is described above.
      </label>
      <ErrorNote error={record.error} />
      <Button type="submit" disabled={!ready || record.isPending}>
        <ShieldCheck /> Record consent
      </Button>
    </form>
  );
}

function ConsentRecord({ consent }: { consent: Consent }) {
  return (
    <dl className="grid gap-x-4 gap-y-1 text-sm sm:grid-cols-[auto_1fr]">
      <dt className="text-muted-foreground">Given by</dt>
      <dd>{consent.granted_by}</dd>
      <dt className="text-muted-foreground">Date given</dt>
      <dd>{consent.granted_on}</dd>
      <dt className="text-muted-foreground">Agreed to</dt>
      <dd>{consent.scope}</dd>
      <dt className="text-muted-foreground">Kept at</dt>
      <dd>{consent.evidence}</dd>
      <dt className="text-muted-foreground">Recorded</dt>
      <dd>{formatTime(consent.recorded_at)}</dd>
    </dl>
  );
}

function ConsentCard({ narrator }: { narrator: NarratorDetail }) {
  const client = useQueryClient();
  const withdraw = useMutation({
    mutationFn: () => api.withdrawConsent(narrator.profile.id),
    onSuccess: () => void client.invalidateQueries({ queryKey: ["narrators"] }),
  });
  const past = narrator.history.filter((c) => c.id !== narrator.consent?.id);
  return (
    <Card title="Consent to voice adaptation" actions={<ConsentBadge consent={narrator.consent} />}>
      {narrator.consent ? (
        <div className="space-y-3">
          <ConsentRecord consent={narrator.consent} />
          <ErrorNote error={withdraw.error} />
          <Button
            variant="outline"
            size="sm"
            disabled={withdraw.isPending}
            onClick={() => {
              const question =
                `Withdraw ${narrator.profile.name}'s consent? Training this voice will be refused until ` +
                "consent is recorded again. The record stays in the history.";
              if (window.confirm(question)) withdraw.mutate();
            }}
          >
            <ShieldOff /> Withdraw consent
          </Button>
        </div>
      ) : (
        <ConsentForm key={narrator.history.length} narrator={narrator} />
      )}
      {past.length > 0 && (
        <details className="mt-4 border-t border-border pt-3">
          <summary className="cursor-pointer text-sm">Earlier records ({past.length})</summary>
          <ul className="mt-2 space-y-3">
            {past.map((c) => (
              <li key={c.id} className="space-y-1">
                <ConsentRecord consent={c} />
                {c.withdrawn_at && <p className="text-xs text-warning">Withdrawn {formatTime(c.withdrawn_at)}</p>}
              </li>
            ))}
          </ul>
        </details>
      )}
    </Card>
  );
}

function Notes({ narrator }: { narrator: NarratorDetail }) {
  const client = useQueryClient();
  const [notes, setNotes] = useState(narrator.profile.notes);
  const save = useMutation({
    mutationFn: () => api.setNarratorNotes(narrator.profile.id, notes),
    onSuccess: () => void client.invalidateQueries({ queryKey: ["narrators"] }),
  });
  return (
    <Card title="Voice and style">
      <form
        className="space-y-2"
        onSubmit={(e) => {
          e.preventDefault();
          save.mutate();
        }}
      >
        <Textarea
          aria-label="Voice and style notes"
          rows={4}
          maxLength={5000}
          placeholder="How this narrator sounds: pace, warmth, accents, how they voice characters."
          value={notes}
          onChange={(e) => setNotes(e.target.value)}
        />
        <ErrorNote error={save.error} />
        <Button type="submit" size="sm" variant="outline" disabled={notes === narrator.profile.notes || save.isPending}>
          Save notes
        </Button>
      </form>
    </Card>
  );
}

function Uses({ narrator }: { narrator: NarratorDetail }) {
  return (
    <Card title="In the library">
      <div className="grid gap-5 text-sm md:grid-cols-2">
        <section>
          <h3 className="mb-1 text-xs font-medium text-muted-foreground">Trained voices</h3>
          {narrator.voices.length === 0 && <p className="text-muted-foreground">None yet.</p>}
          <ul className="space-y-1">
            {narrator.voices.map((v) => (
              <li key={v.id}>
                <Link className="text-primary underline" to="/training">
                  {v.name}
                </Link>{" "}
                <span className="text-muted-foreground">
                  · {v.latest_step === null ? "no checkpoint" : `step ${v.latest_step}`}
                </span>
                {v.series.map((s) => (
                  <span key={s.series_id} className="ml-1 text-xs text-muted-foreground">
                    · reads {s.series} at step {s.step}
                  </span>
                ))}
              </li>
            ))}
          </ul>
        </section>
        <section>
          <h3 className="mb-1 text-xs font-medium text-muted-foreground">Datasets</h3>
          {narrator.datasets.length === 0 && <p className="text-muted-foreground">None yet.</p>}
          <ul className="space-y-1">
            {narrator.datasets.map((d) => (
              <li key={d.id}>
                <Link className="text-primary underline" to="/datasets">
                  {d.name}
                </Link>{" "}
                <span className="text-muted-foreground">· {formatDuration(d.included_secs)} included</span>
              </li>
            ))}
          </ul>
        </section>
        <section>
          <h3 className="mb-1 text-xs font-medium text-muted-foreground">Recordings</h3>
          {narrator.recordings.length === 0 && <p className="text-muted-foreground">None credit this name.</p>}
          <ul className="space-y-1">
            {narrator.recordings.map((r) => (
              <li key={r.id}>
                <Link className="text-primary underline" to="/library">
                  {r.title}
                </Link>{" "}
                <span className="text-muted-foreground">· {formatDuration(r.duration_secs)}</span>
              </li>
            ))}
          </ul>
        </section>
        <section>
          <h3 className="mb-1 text-xs font-medium text-muted-foreground">Productions credited</h3>
          {narrator.productions.length === 0 && <p className="text-muted-foreground">None yet.</p>}
          <ul className="space-y-1">
            {narrator.productions.map((p) => (
              <li key={p.id}>
                <Link className="text-primary underline" to={`/quality?production=${p.id}`}>
                  {p.title}
                </Link>
              </li>
            ))}
          </ul>
        </section>
      </div>
    </Card>
  );
}

function Profile({ id, onDeleted }: { id: string; onDeleted: () => void }) {
  const client = useQueryClient();
  const detail = useQuery({ queryKey: ["narrators", id], queryFn: () => api.narrator(id) });
  const remove = useMutation({
    mutationFn: () => api.deleteNarrator(id),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: ["narrators"] });
      onDeleted();
    },
  });
  if (detail.error) return <ErrorNote error={detail.error} />;
  if (!detail.data) return <Loading />;
  const narrator = detail.data;
  return (
    <div className="space-y-4">
      <div className="flex items-center justify-between gap-3">
        <h2 className="text-lg font-semibold">{narrator.profile.name}</h2>
        {narrator.history.length === 0 && (
          <Button
            variant="ghost"
            size="sm"
            disabled={remove.isPending}
            onClick={() => {
              if (window.confirm(`Remove ${narrator.profile.name}'s profile? Recordings and voices keep the name.`)) {
                remove.mutate();
              }
            }}
          >
            <Trash2 /> Remove profile
          </Button>
        )}
      </div>
      <ErrorNote error={remove.error} />
      <ConsentCard narrator={narrator} />
      <Notes key={narrator.profile.notes} narrator={narrator} />
      <Uses narrator={narrator} />
    </div>
  );
}

function NoProfile({ name, onCreated }: { name: string; onCreated: (name: string) => void }) {
  const client = useQueryClient();
  const create = useMutation({
    mutationFn: () => api.createNarrator(name),
    onSuccess: (narrator) => {
      void client.invalidateQueries({ queryKey: ["narrators"] });
      onCreated(narrator.name);
    },
  });
  return (
    <Card title={name}>
      <p className="text-sm text-muted-foreground">
        Your library credits this narrator, but they have no profile. A profile holds notes on how the voice should
        sound and the consent that allows training it.
      </p>
      <ErrorNote error={create.error} />
      <Button className="mt-3" disabled={create.isPending} onClick={() => create.mutate()}>
        <Plus /> Create profile
      </Button>
    </Card>
  );
}

export default function NarratorsPage() {
  const [params, setParams] = useSearchParams();
  const narrators = useQuery({ queryKey: ["narrators"], queryFn: api.narrators });
  const list = narrators.data ?? [];
  const wanted = params.get("name");
  const current = (wanted ? list.find((n) => sameName(n.name, wanted)) : undefined) ?? list[0];
  const choose = (name: string) => setParams({ name });

  return (
    <>
      <PageHeader
        title="Narrators"
        description="Whose voices your library holds, how each should sound, and the consent that allows a model to be trained on them."
      />
      <ErrorNote error={narrators.error} />
      {!narrators.data && !narrators.error && <Loading />}
      {narrators.data && (
        <div className="grid gap-4 lg:grid-cols-3">
          <Card title="Narrators">
            {list.length === 0 && (
              <Empty>
                No narrators yet. Import recordings in the{" "}
                <Link className="text-primary underline" to="/library">
                  library
                </Link>{" "}
                or add one below.
              </Empty>
            )}
            <NarratorList narrators={list} selected={current?.name} onSelect={(n) => choose(n.name)} />
            <AddNarrator onCreated={choose} />
          </Card>
          <div className="lg:col-span-2">
            {current?.profile ? (
              <Profile key={current.profile.id} id={current.profile.id} onDeleted={() => setParams({})} />
            ) : (
              current && <NoProfile name={current.name} onCreated={choose} />
            )}
          </div>
        </div>
      )}
    </>
  );
}

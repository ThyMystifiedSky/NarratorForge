import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Plus, Sparkles, Square, Trash2 } from "lucide-react";
import { useState, type FormEvent } from "react";
import { Link } from "react-router";

import { Button } from "@/components/ui/button";
import { Field, Input, Select } from "@/components/ui/field";
import { Card, Empty, ErrorNote, Loading, Meter, PageHeader } from "@/components/ui/layout";
import { api, type Character, type LibraryBook, type Quote } from "@/lib/api";

const PAGE = 25;
/** A long series has hundreds of names; the most talkative come first. */
const CAST_SHOWN = 12;

function useRefresh() {
  const client = useQueryClient();
  return () => {
    for (const key of ["characters", "quotes", "series", "library", "jobs"]) {
      void client.invalidateQueries({ queryKey: [key] });
    }
  };
}

function CharacterRow({ character, others }: { character: Character; others: Character[] }) {
  const refresh = useRefresh();
  const [name, setName] = useState(character.name);
  const [voice, setVoice] = useState(character.voice_description);
  const save = useMutation({
    mutationFn: () => api.changeCharacter(character.id, { name, voice_description: voice }),
    onSettled: refresh,
  });
  const merge = useMutation({
    mutationFn: (into: string) => api.mergeCharacter(character.id, into),
    onSettled: refresh,
  });
  const remove = useMutation({ mutationFn: () => api.deleteCharacter(character.id), onSettled: refresh });
  const clearReference = useMutation({
    mutationFn: () => api.clearCharacterReference(character.id),
    onSettled: refresh,
  });
  const changed = name !== character.name || voice !== character.voice_description;
  const references = Object.entries(character.reference_variants ?? {});

  return (
    <li className="space-y-1.5 py-3">
      <div className="flex flex-wrap items-center gap-2">
        <Input
          className="w-56"
          aria-label={`Name of ${character.name}`}
          value={name}
          onChange={(e) => setName(e.target.value)}
        />
        <Input
          className="min-w-48 flex-1"
          aria-label={`Voice of ${character.name}`}
          placeholder="How they sound, e.g. an old man, hoarse and slow"
          value={voice}
          onChange={(e) => setVoice(e.target.value)}
        />
        <span className="w-20 text-right text-xs text-muted-foreground">{character.quotes} quotes</span>
      </div>
      <p className="text-xs text-muted-foreground">
        {character.description}
        {character.aliases.length > 0 && ` Also: ${character.aliases.join(", ")}.`}
      </p>
      {(character.reference_sample_id || references.length > 0) && (
        <div className="flex flex-wrap items-center gap-2 text-xs">
          {character.reference_sample_id && (
            <Link className="text-primary underline" to={`/alignment?sample=${character.reference_sample_id}`}>
              Default reference
            </Link>
          )}
          {references.map(([delivery, sample]) => (
            <Link className="text-primary underline" key={delivery} to={`/alignment?sample=${sample}`}>
              {delivery} reference
            </Link>
          ))}
          <Button size="sm" variant="ghost" disabled={clearReference.isPending} onClick={() => clearReference.mutate()}>
            Clear {references.length ? "references" : "reference"}
          </Button>
        </div>
      )}
      <div className="flex flex-wrap items-center gap-2">
        {changed && (
          <Button size="sm" disabled={save.isPending || !name.trim()} onClick={() => save.mutate()}>
            Save
          </Button>
        )}
        {others.length > 0 && (
          <Select
            className="w-52"
            aria-label={`Merge ${character.name} into`}
            value=""
            onChange={(e) => {
              if (e.target.value) merge.mutate(e.target.value);
            }}
          >
            <option value="">Same person as…</option>
            {others.map((other) => (
              <option key={other.id} value={other.id}>
                {other.name}
              </option>
            ))}
          </Select>
        )}
        <Button
          variant="ghost"
          size="icon"
          aria-label={`Delete ${character.name}`}
          onClick={() => {
            if (window.confirm(`Delete “${character.name}”? Their quotes become unknown.`)) {
              remove.mutate();
            }
          }}
        >
          <Trash2 />
        </Button>
      </div>
      <ErrorNote error={save.error ?? merge.error ?? remove.error ?? clearReference.error} />
    </li>
  );
}

function Cast({ series }: { series: string }) {
  const refresh = useRefresh();
  const characters = useQuery({ queryKey: ["characters", series], queryFn: () => api.characters(series) });
  const [name, setName] = useState("");
  const [all, setAll] = useState(false);
  const add = useMutation({
    mutationFn: () => api.addCharacter(series, name),
    onSuccess: () => setName(""),
    onSettled: refresh,
  });
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (name.trim()) add.mutate();
  };
  return (
    <Card title="Characters in this series">
      <ErrorNote error={characters.error ?? add.error} />
      {characters.isPending && <Loading />}
      {characters.data?.length === 0 && <Empty>No characters yet. Analyze a book to find them.</Empty>}
      <ul className="divide-y divide-border">
        {characters.data?.slice(0, all ? undefined : CAST_SHOWN).map((character) => (
          // A change on the server replaces the row, so its fields start afresh.
          <CharacterRow
            key={`${character.id}-${character.name}-${character.voice_description}`}
            character={character}
            others={characters.data.filter((c) => c.id !== character.id)}
          />
        ))}
      </ul>
      {(characters.data?.length ?? 0) > CAST_SHOWN && (
        <Button variant="outline" size="sm" onClick={() => setAll(!all)}>
          {all ? "Show fewer" : `Show all ${characters.data?.length} characters`}
        </Button>
      )}
      <form className="mt-3 flex items-end gap-2" onSubmit={submit}>
        <div className="max-w-xs flex-1">
          <Field label="Add a character">
            {(a11y) => <Input {...a11y} value={name} onChange={(e) => setName(e.target.value)} />}
          </Field>
        </div>
        <Button type="submit" variant="outline" disabled={!name.trim() || add.isPending}>
          <Plus /> Add
        </Button>
      </form>
    </Card>
  );
}

function FindReferences({ book, series }: { book: string; series: string }) {
  const client = useQueryClient();
  const [chosen, select] = useState<string[]>([]);
  const [consent, setConsent] = useState(false);
  const datasets = useQuery({ queryKey: ["datasets"], queryFn: api.datasets });
  const search = useMutation({
    mutationFn: () => api.findCharacterReferences(series, book, chosen, consent),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: ["characters", series] });
      void client.invalidateQueries({ queryKey: ["datasets"] });
    },
  });
  const canSearch = chosen.length > 0 && consent && !search.isPending;
  return (
    <Card title="Find recorded character voices">
      <p className="text-sm text-muted-foreground">
        Use ebook-aligned datasets from earlier books to find references for each kind of dialogue. Production chooses a matching clip for each passage and uses the default when needed.
      </p>
      <fieldset className="my-3 max-h-40 space-y-1 overflow-y-auto">
        <legend className="text-sm">Source datasets</legend>
        {datasets.data?.filter((dataset) => dataset.text_source === "ebook" && dataset.included > 0).map((dataset) => (
          <label className="flex items-center gap-2 text-sm" key={dataset.id}>
            <input type="checkbox" checked={chosen.includes(dataset.id)} disabled={search.isPending}
              onChange={(event) => select((ids) => event.target.checked
                ? [...ids, dataset.id] : ids.filter((id) => id !== dataset.id))} />
            {dataset.name}
          </label>
        ))}
      </fieldset>
      <label className="mb-3 flex gap-2 text-sm">
        <input type="checkbox" checked={consent} disabled={search.isPending} onChange={(event) => setConsent(event.target.checked)} />
        I have the rights and the narrator’s consent to use these performances as references.
      </label>
      <Button size="sm" disabled={!canSearch} onClick={() => search.mutate()}>
        {search.isPending ? "Finding references…" : "Find and save references"}
      </Button>
      {search.data && (
        <p className="mt-2 text-sm" role="status">
          {search.data.references_added} clips added. {search.data.with_reference} of {search.data.speakers} named speakers have a reference.
          {" "}{search.data.named_quotes} of {search.data.total_quotes} quoted passages have a speaker label.
          {search.data.dataset_id && (
            <> <Link className="underline" to={`/alignment?dataset=${search.data.dataset_id}`}>Review the new clips</Link></>
          )}
        </p>
      )}
      <ErrorNote error={datasets.error ?? search.error} />
    </Card>
  );
}

function QuoteRow({ quote, index, cast }: { quote: Quote; index: number; cast: Character[] }) {
  const refresh = useRefresh();
  const speaker = useMutation({
    mutationFn: (id: string | null) => api.setSpeaker(quote.id, id),
    onSettled: refresh,
  });
  return (
    <li className="flex flex-wrap items-start gap-3 py-3">
      <p className="min-w-60 flex-1 text-sm">
        <span className="text-muted-foreground">{quote.before.slice(-90)}</span>
        <mark className="bg-primary/15 text-foreground">{quote.text}</mark>
        <span className="text-muted-foreground">{quote.after.slice(0, 90)}</span>
      </p>
      <div className="w-52 space-y-1">
        <Select
          aria-label={`Speaker of quote ${index}`}
          value={quote.character_id ?? ""}
          onChange={(e) => speaker.mutate(e.target.value || null)}
        >
          <option value="">Unknown</option>
          {cast.map((character) => (
            <option key={character.id} value={character.id}>
              {character.name}
            </option>
          ))}
        </Select>
        {quote.source === "user" && <p className="text-xs text-muted-foreground">Set by you</p>}
        <ErrorNote error={speaker.error} />
      </div>
    </li>
  );
}

function Dialogue({ book }: { book: LibraryBook }) {
  const refresh = useRefresh();
  const [unknown, setUnknown] = useState(false);
  const [chapter, setChapter] = useState<number>();
  const [offset, setOffset] = useState(0);
  const llm = useQuery({ queryKey: ["llm"], queryFn: api.llm });
  const jobs = useQuery({ queryKey: ["jobs"], queryFn: api.jobs });
  const chapters = useQuery({
    queryKey: ["library", "book", book.id],
    queryFn: () => api.bookChapters(book.id),
  });
  const page = useQuery({
    queryKey: ["quotes", book.id, unknown, offset, chapter],
    queryFn: () => api.quotes(book.id, unknown, offset, PAGE, chapter),
  });
  const cast = useQuery({
    queryKey: ["characters", book.series_id],
    queryFn: () => api.characters(book.series_id ?? ""),
    enabled: book.series_id !== null,
  });
  const analyze = useMutation({
    mutationFn: (restart: boolean) =>
      api.analyzeBook(book.id, restart, chapter === undefined ? undefined : [chapter]),
    onSettled: refresh,
  });
  const cancel = useMutation({ mutationFn: api.cancelJob, onSettled: refresh });

  const latest = jobs.data?.find((j) => j.kind === "character_analysis" && j.params.book_id === book.id);
  const running = latest?.status === "queued" || latest?.status === "running";
  const counts = page.data?.counts;
  const noModel = llm.data && !llm.data.model;

  return (
    <Card title="Dialogue">
      {noModel && (
        <p className="mb-3 text-sm text-warning">
          Choose a language model in <Link className="underline" to="/settings">Settings</Link> first.
        </p>
      )}
      {llm.data?.error && !noModel && <p className="mb-3 text-sm text-warning">{llm.data.error}</p>}
      <div className="flex flex-wrap items-center gap-2">
        <Select aria-label="Chapters to analyze" value={chapter ?? ""} disabled={running || analyze.isPending}
          onChange={(event) => {
            setChapter(event.target.value === "" ? undefined : Number(event.target.value));
            setOffset(0);
          }}>
          <option value="">All chapters</option>
          {chapters.data?.map((item) => (
            <option key={item.position} value={item.position}>
              {item.title || `Section ${item.position + 1}`}
            </option>
          ))}
        </Select>
        <Button disabled={running || analyze.isPending || noModel} onClick={() => analyze.mutate(false)}>
          <Sparkles /> {chapter === undefined ? "Analyze new chapters" : "Analyze chapter"}
        </Button>
        {counts !== undefined && counts.analyzed_chapters > 0 && (
          <Button variant="outline" disabled={running || analyze.isPending} onClick={() => analyze.mutate(true)}>
            {chapter === undefined ? "Read all again" : "Read chapter again"}
          </Button>
        )}
        {running && latest && (
          <Button variant="outline" onClick={() => cancel.mutate(latest.id)}>
            <Square /> Cancel
          </Button>
        )}
      </div>
      <p className="mt-2 text-xs text-muted-foreground">
        Labels one passage at a time. Your corrections are always kept.
      </p>
      {running && latest && (
        <div className="mt-3 space-y-1">
          <Meter label="Analysis progress" value={latest.progress} max={1} />
          <p role="status" className="text-xs text-muted-foreground">
            {latest.message ?? "Waiting for the GPU"}
          </p>
        </div>
      )}
      {latest?.status === "failed" && <ErrorNote error={new Error(latest.error ?? "The analysis failed.")} />}
      <ErrorNote error={analyze.error ?? cancel.error ?? page.error ?? chapters.error} />

      {counts !== undefined && counts.total > 0 && (
        <>
          <div className="mt-4 flex flex-wrap items-center gap-3 text-sm">
            <span>
              {chapter === undefined ? "" : "Across the book · "}{counts.total} quotes · {counts.unknown} unknown · {counts.corrected} set by you
            </span>
            <label className="flex items-center gap-2">
              <input
                type="checkbox"
                checked={unknown}
                onChange={(e) => {
                  setUnknown(e.target.checked);
                  setOffset(0);
                }}
              />
              Only unknown
            </label>
            <Button variant="outline" size="sm" disabled={offset === 0} onClick={() => setOffset(offset - PAGE)}>
              Previous
            </Button>
            <Button
              variant="outline"
              size="sm"
              disabled={(page.data?.quotes.length ?? 0) < PAGE}
              onClick={() => setOffset(offset + PAGE)}
            >
              Next
            </Button>
          </div>
          <ul className="divide-y divide-border">
            {page.data?.quotes.map((quote, i) => (
              <QuoteRow key={quote.id} quote={quote} index={offset + i + 1} cast={cast.data ?? []} />
            ))}
          </ul>
        </>
      )}
    </Card>
  );
}

export default function CharactersPage() {
  const books = useQuery({ queryKey: ["library", "books"], queryFn: api.books });
  const [chosen, setChosen] = useState("");
  const book = books.data?.find((b) => b.id === chosen) ?? books.data?.[0];

  return (
    <>
      <PageHeader
        title="Characters"
        description="Who speaks in each book, found by a language model and corrected by you."
      />
      <ErrorNote error={books.error} />
      {books.isPending && <Loading />}
      {books.data?.length === 0 && <Empty>Import an ebook in the audiobook library first.</Empty>}
      {book && (
        <div className="space-y-4">
          <div className="max-w-md">
            <Field label="Ebook">
              {(a11y) => (
                <Select {...a11y} value={book.id} onChange={(e) => setChosen(e.target.value)}>
                  {books.data?.map((b) => (
                    <option key={b.id} value={b.id}>
                      {b.title}
                    </option>
                  ))}
                </Select>
              )}
            </Field>
          </div>
          {book.series_id && (
            <>
              <Cast series={book.series_id} />
              <FindReferences key={book.id} series={book.series_id} book={book.id} />
            </>
          )}
          <Dialogue key={book.id} book={book} />
        </div>
      )}
    </>
  );
}

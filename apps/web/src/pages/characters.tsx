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
  const changed = name !== character.name || voice !== character.voice_description;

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
      <ErrorNote error={save.error ?? merge.error ?? remove.error} />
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
  const [offset, setOffset] = useState(0);
  const llm = useQuery({ queryKey: ["llm"], queryFn: api.llm });
  const jobs = useQuery({ queryKey: ["jobs"], queryFn: api.jobs });
  const page = useQuery({
    queryKey: ["quotes", book.id, unknown, offset],
    queryFn: () => api.quotes(book.id, unknown, offset, PAGE),
  });
  const cast = useQuery({
    queryKey: ["characters", book.series_id],
    queryFn: () => api.characters(book.series_id ?? ""),
    enabled: book.series_id !== null,
  });
  const analyze = useMutation({
    mutationFn: (restart: boolean) => api.analyzeBook(book.id, restart),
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
        <Button disabled={running || analyze.isPending || noModel} onClick={() => analyze.mutate(false)}>
          <Sparkles /> Analyze new chapters
        </Button>
        {counts !== undefined && counts.analyzed_chapters > 0 && (
          <Button variant="outline" disabled={running || analyze.isPending} onClick={() => analyze.mutate(true)}>
            Read all again
          </Button>
        )}
        {running && latest && (
          <Button variant="outline" onClick={() => cancel.mutate(latest.id)}>
            <Square /> Cancel
          </Button>
        )}
      </div>
      <p className="mt-2 text-xs text-muted-foreground">
        Uses the whole book, one passage at a time. Your corrections are always kept.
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
      <ErrorNote error={analyze.error ?? cancel.error ?? page.error} />

      {counts !== undefined && counts.total > 0 && (
        <>
          <div className="mt-4 flex flex-wrap items-center gap-3 text-sm">
            <span>
              {counts.total} quotes · {counts.unknown} unknown · {counts.corrected} set by you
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
          {book.series_id && <Cast series={book.series_id} />}
          <Dialogue key={book.id} book={book} />
        </div>
      )}
    </>
  );
}

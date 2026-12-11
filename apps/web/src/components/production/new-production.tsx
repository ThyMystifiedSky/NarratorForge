import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { Link } from "react-router";

import { Button } from "@/components/ui/button";
import { Field, Input, Select } from "@/components/ui/field";
import { ErrorNote, Loading } from "@/components/ui/layout";
import { api, type ProductionInput } from "@/lib/api";

/** Chooses a clip from a dataset to hold the voice steady across passages. */
function ReferencePicker({ chosen, onChoose }: { chosen: string; onChoose: (id: string) => void }) {
  const datasets = useQuery({ queryKey: ["datasets"], queryFn: api.datasets });
  const [datasetId, setDatasetId] = useState("");
  const [playing, setPlaying] = useState("");
  const [offset, setOffset] = useState(0);
  const pageSize = 6;
  const samples = useQuery({
    queryKey: ["datasets", datasetId, "samples", "included", offset, pageSize + 1],
    queryFn: () => api.samples(datasetId, "included", offset, pageSize + 1),
    enabled: datasetId !== "",
  });

  return (
    <div className="space-y-2">
      <Field label="Reference clip from a dataset (optional)" hint="Keeps one voice from passage to passage.">
        {(a11y) => (
          <Select
            {...a11y}
            value={datasetId}
            onChange={(e) => {
              setDatasetId(e.target.value);
              setOffset(0);
              setPlaying("");
              onChoose("");
            }}
          >
            <option value="">No reference clip</option>
            {datasets.data?.map((d) => (
              <option key={d.id} value={d.id}>
                {d.narrator ? `${d.narrator} · ${d.name}` : d.name}
              </option>
            ))}
          </Select>
        )}
      </Field>
      <ul className="space-y-2">
        {samples.data?.slice(0, pageSize).map((sample) => (
          <li key={sample.id} className="space-y-1 text-sm">
            <label className="flex items-start gap-2">
              <input
                type="radio"
                name="reference"
                className="mt-1"
                checked={chosen === sample.id}
                onChange={() => onChoose(sample.id)}
              />
              <span>{sample.corrected ?? sample.text}</span>
            </label>
            {playing === sample.id ? (
              // eslint-disable-next-line jsx-a11y/media-has-caption -- the text is shown above
              <audio controls autoPlay src={api.sampleAudioUrl(sample.id)} className="h-8 w-full" />
            ) : (
              <Button variant="outline" size="sm" onClick={() => setPlaying(sample.id)}>
                Listen
              </Button>
            )}
          </li>
        ))}
      </ul>
      <ErrorNote error={samples.error} />
      {(offset > 0 || (samples.data?.length ?? 0) > pageSize) && (
        <div className="flex gap-2">
          {[-1, 1].map((direction) => (
            <Button key={direction} variant="outline" size="sm"
              disabled={direction < 0 ? offset === 0 : (samples.data?.length ?? 0) <= pageSize}
              onClick={() => {
                setOffset(offset + direction * pageSize);
                setPlaying("");
                onChoose("");
              }}>
              {direction < 0 ? "Previous clips" : "Next clips"}
            </Button>
          ))}
        </div>
      )}
    </div>
  );
}

export function NewProduction({ onCreated }: { onCreated: (id: string) => void }) {
  const client = useQueryClient();
  const books = useQuery({ queryKey: ["library", "books"], queryFn: api.books });
  const providers = useQuery({ queryKey: ["providers"], queryFn: api.providers });
  const training = useQuery({ queryKey: ["training"], queryFn: api.training });
  const [bookId, setBookId] = useState("");
  const [skipped, setSkipped] = useState<number[]>([]);
  const [provider, setProvider] = useState("");
  const [voice, setVoice] = useState("");
  const [description, setDescription] = useState("");
  const [reference, setReference] = useState("");
  const [audioOnly, setAudioOnly] = useState(false);
  const [consent, setConsent] = useState(false);
  const [automatic, setAutomatic] = useState(true);
  const [remember, setRemember] = useState(false);
  const [characterVoices, setCharacterVoices] = useState<boolean | undefined>();

  const book = books.data?.find((b) => b.id === bookId) ?? books.data?.[0];
  const chapters = useQuery({
    queryKey: ["library", "book", book?.id],
    queryFn: () => api.bookChapters(book?.id ?? ""),
    enabled: book !== undefined,
  });
  const cast = useQuery({
    queryKey: ["characters", book?.series_id],
    queryFn: () => api.characters(book?.series_id ?? ""),
    enabled: Boolean(book?.series_id),
  });
  const voiced = (cast.data ?? []).filter((c) => c.voice_description || c.reference_sample_id || Object.keys(c.reference_variants ?? {}).length > 0);
  const included = (chapters.data ?? []).filter((c) => !skipped.includes(c.position));
  const available = (providers.data ?? []).filter((p) => p.available);
  const voices = (training.data?.runs ?? []).filter((r) => r.checkpoints.some((c) => c.step > 0));

  const create = useMutation({
    mutationFn: () => {
      const [run, step] = voice.split(":");
      const input: ProductionInput = {
        book_id: book?.id ?? "",
        automatic,
        remember_series_voice: Boolean(remember && book?.series_id && voice) || undefined,
        chapters: included.map((c) => c.position),
        provider: provider || undefined,
        voice_run: run || undefined,
        voice_step: step ? Number(step) : undefined,
        voice_description: description || undefined,
        reference_sample_id: reference || undefined,
        audio_only_reference: (Boolean(reference) && audioOnly) || undefined,
        consent,
        character_voices: characterVoices,
      };
      return api.createProduction(input);
    },
    onSuccess: (production) => {
      onCreated(production.id);
      void client.invalidateQueries({ queryKey: ["productions"] });
    },
  });

  if (!books.data) return books.error ? <ErrorNote error={books.error} /> : <Loading />;
  if (!book) {
    return (
      <p className="text-sm text-muted-foreground">
        Import an ebook in the <Link to="/library" className="underline">library</Link> first.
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
      <Field label="Ebook">
        {(a11y) => (
          <Select
            {...a11y}
            value={book.id}
            onChange={(e) => {
              setBookId(e.target.value);
              setSkipped([]);
              setCharacterVoices(undefined);
              setRemember(false);
            }}
          >
            {books.data.map((b) => (
              <option key={b.id} value={b.id}>
                {b.title}
              </option>
            ))}
          </Select>
        )}
      </Field>
      <details>
        <summary className="cursor-pointer text-sm">
          Sections: {included.length} of {chapters.data?.length ?? 0} (leave out front matter here)
        </summary>
        {chapters.data && chapters.data.length > 1 && (
          <div className="mt-2 flex gap-2">
            <Button type="button" size="sm" variant="outline"
              disabled={included.length === chapters.data.length} onClick={() => setSkipped([])}>
              Select all sections
            </Button>
            <Button type="button" size="sm" variant="outline" disabled={!included.length}
              onClick={() => setSkipped((chapters.data ?? []).map(c => c.position))}>
              Clear selection
            </Button>
          </div>
        )}
        <ul className="mt-2 max-h-48 space-y-1 overflow-y-auto text-sm">
          {chapters.data?.map((chapter) => (
            <li key={chapter.position}>
              <label className="flex items-center gap-2">
                <input
                  type="checkbox"
                  checked={!skipped.includes(chapter.position)}
                  onChange={(e) =>
                    setSkipped((now) =>
                      e.target.checked
                        ? now.filter((p) => p !== chapter.position)
                        : [...now, chapter.position],
                    )
                  }
                />
                <span className="truncate">{chapter.title ?? `Section ${chapter.position + 1}`}</span>
                <span className="text-xs text-muted-foreground">{chapter.words} words</span>
              </label>
            </li>
          ))}
        </ul>
      </details>
      <details>
        <summary className="cursor-pointer text-sm">Voice and production settings</summary>
        <div className="mt-3 space-y-3">
      {available.length > 1 && (
        <Field label="Engine">
          {(a11y) => (
            <Select {...a11y} value={provider} onChange={(e) => setProvider(e.target.value)}>
              {available.map((option, index) => (
                <option key={option.id} value={index === 0 ? "" : option.id}>
                  {option.display_name}
                </option>
              ))}
            </Select>
          )}
        </Field>
      )}
      {voices.length > 0 && (
        <Field label="Trained voice">
          {(a11y) => (
            <Select {...a11y} value={voice} onChange={(e) => setVoice(e.target.value)}>
              <option value="">{automatic ? "Use series narrator when available" : "None (base model)"}</option>
              {voices.map(({ run, checkpoints }) => (
                <optgroup key={run.id} label={`${run.narrator} · ${run.name}`}>
                  {checkpoints
                    .filter((c) => c.step > 0)
                    .map((c) => (
                      <option key={c.step} value={`${run.id}:${c.step}`}>
                        {run.name}, step {c.step}
                      </option>
                    ))}
                </optgroup>
              ))}
            </Select>
          )}
        </Field>
      )}
      {book.series_id && voice && <label className="flex items-center gap-2 text-sm">
        <input type="checkbox" checked={remember} onChange={e => setRemember(e.target.checked)} />
        Use this checkpoint for future audiobooks in this series
      </label>}
      <Field label="Voice description (optional)" hint="For example: an older man, warm and unhurried.">
        {(a11y) => (
          <Input {...a11y} value={description} maxLength={200} onChange={(e) => setDescription(e.target.value)} />
        )}
      </Field>
      <ReferencePicker chosen={reference} onChoose={(id) => {
        setReference(id);
        setConsent(false);
      }} />
      {reference && (
        <Field label="How to use the reference">
          {(a11y) => (
            <Select {...a11y} value={audioOnly ? "audio" : "continuation"}
              onChange={(e) => setAudioOnly(e.target.value === "audio")}>
              <option value="continuation">Continue the clip using its transcript</option>
              <option value="audio">Use the voice from the audio alone</option>
            </Select>
          )}
        </Field>
      )}
      {reference && (
        <label className="flex items-start gap-2 text-sm">
          <input type="checkbox" className="mt-1" checked={consent} onChange={(e) => setConsent(e.target.checked)} />
          I have the rights to this recording and the speaker&apos;s consent to use their voice.
        </label>
      )}
      {voiced.length > 0 ? (
        <label className="flex items-start gap-2 text-sm">
          <input
            type="checkbox"
            className="mt-1"
            checked={characterVoices ?? automatic}
            onChange={(e) => setCharacterVoices(e.target.checked)}
          />
          <span>
            Give characters their own voices
            <span className="block text-xs text-muted-foreground">
              {voiced.map((c) => c.name).join(", ")}. Quotes are generated apart from the narration
              around them.
            </span>
          </span>
        </label>
      ) : (
        <p className="text-xs text-muted-foreground">
          For character voices, analyze this book and set a voice description or recorded reference on the{" "}
          <Link to="/characters" className="underline">Characters</Link> page.
        </p>
      )}
      <label className="flex items-center gap-2 text-sm">
        <input type="checkbox" checked={!automatic} onChange={e => setAutomatic(!e.target.checked)} />
        Prepare only so I can review before generating
      </label>
        </div>
      </details>
      {!automatic && !voice && !reference && (
        <p className="text-xs text-muted-foreground">
          NarratorForge will create a narrator voice you can preview before generating the book.
        </p>
      )}
      {automatic && <p className="text-sm text-muted-foreground">
        Generates the selected sections and exports a chaptered M4B. The server keeps working when you close this tab.
      </p>}
      <ErrorNote error={create.error ?? chapters.error} />
      <Button type="submit" disabled={create.isPending || included.length === 0 || (reference !== "" && !consent)}>
        {automatic ? "Generate audiobook" : "Prepare audiobook"}
      </Button>
    </form>
  );
}

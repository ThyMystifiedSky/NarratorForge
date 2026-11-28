import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Plus, Trash2 } from "lucide-react";
import { useState, type FormEvent } from "react";

import { Button } from "@/components/ui/button";
import { Field, Input, Select } from "@/components/ui/field";
import { Card, Empty, ErrorNote, Loading, PageHeader } from "@/components/ui/layout";
import { api, type LibraryBook, type Series } from "@/lib/api";

function useRefresh() {
  const client = useQueryClient();
  return () => {
    for (const key of ["series", "library", "characters", "quotes"]) {
      void client.invalidateQueries({ queryKey: [key] });
    }
  };
}

function BookRow({ book, series }: { book: LibraryBook; series: Series[] }) {
  const refresh = useRefresh();
  const [number, setNumber] = useState(book.series_number?.toString() ?? "");
  const place = useMutation({
    mutationFn: (to: { series: string | null; number: string }) =>
      api.setBookSeries(book.id, to.series, to.number.trim() === "" ? null : Number(to.number)),
    onSettled: refresh,
  });
  return (
    <li className="space-y-1.5 py-3">
      <div className="flex flex-wrap items-center gap-2">
        <span className="min-w-48 flex-1 text-sm">{book.title}</span>
        <Select
          className="w-56"
          aria-label={`Series of ${book.title}`}
          value={book.series_id ?? ""}
          onChange={(e) => place.mutate({ series: e.target.value || null, number })}
        >
          <option value="">Not in a series</option>
          {series.map((s) => (
            <option key={s.id} value={s.id}>
              {s.name}
            </option>
          ))}
        </Select>
        <Input
          className="w-20"
          type="number"
          min="0"
          step="any"
          placeholder="No."
          aria-label={`Number of ${book.title} in its series`}
          disabled={!book.series_id}
          value={number}
          onChange={(e) => setNumber(e.target.value)}
          onBlur={() => {
            if (number !== (book.series_number?.toString() ?? "")) {
              place.mutate({ series: book.series_id, number });
            }
          }}
        />
      </div>
      <ErrorNote error={place.error} />
    </li>
  );
}

export default function SeriesPage() {
  const refresh = useRefresh();
  const series = useQuery({ queryKey: ["series"], queryFn: api.series });
  const books = useQuery({ queryKey: ["library", "books"], queryFn: api.books });
  const [name, setName] = useState("");
  const create = useMutation({
    mutationFn: api.createSeries,
    onSuccess: () => setName(""),
    onSettled: refresh,
  });
  const remove = useMutation({ mutationFn: api.deleteSeries, onSettled: refresh });
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (name.trim()) create.mutate(name);
  };

  return (
    <>
      <PageHeader
        title="Book series"
        description="Books in one series share their characters."
      />
      <div className="grid gap-4 xl:grid-cols-2">
        <Card title="Series">
          <form className="flex items-end gap-2" onSubmit={submit}>
            <div className="flex-1">
              <Field label="New series">
                {(a11y) => <Input {...a11y} value={name} onChange={(e) => setName(e.target.value)} />}
              </Field>
            </div>
            <Button type="submit" disabled={create.isPending || !name.trim()}>
              <Plus /> Add
            </Button>
          </form>
          <ErrorNote error={create.error ?? remove.error ?? series.error} />
          {series.isPending && <Loading />}
          {series.data?.length === 0 && <Empty>No series yet.</Empty>}
          <ul className="mt-3 divide-y divide-border">
            {series.data?.map((s) => (
              <li key={s.id} className="flex items-center gap-2 py-2 text-sm">
                <span className="flex-1">{s.name}</span>
                <span className="text-xs text-muted-foreground">
                  {s.books} books · {s.characters} characters
                </span>
                <Button
                  variant="ghost"
                  size="icon"
                  aria-label={`Delete ${s.name}`}
                  onClick={() => {
                    if (window.confirm(`Delete “${s.name}” and its characters? Books are kept.`)) {
                      remove.mutate(s.id);
                    }
                  }}
                >
                  <Trash2 />
                </Button>
              </li>
            ))}
          </ul>
        </Card>
        <Card title="Ebooks">
          <ErrorNote error={books.error} />
          {books.isPending && <Loading />}
          {books.data?.length === 0 && <Empty>Import ebooks in the audiobook library first.</Empty>}
          <ul className="divide-y divide-border">
            {books.data?.map((book) => (
              <BookRow key={book.id} book={book} series={series.data ?? []} />
            ))}
          </ul>
        </Card>
      </div>
    </>
  );
}

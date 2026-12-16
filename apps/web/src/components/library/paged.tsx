import { ChevronLeft, ChevronRight } from "lucide-react";
import { useRef, useState, type ReactNode } from "react";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/field";
import { Empty } from "@/components/ui/layout";

export const PAGE_SIZE = 50;

function Pager({
  noun,
  start,
  count,
  total,
  page,
  last,
  onPage,
}: {
  noun: string;
  start: number;
  count: number;
  total: number;
  page: number;
  last: number;
  onPage: (page: number) => void;
}) {
  return (
    <div className="flex items-center gap-2 text-xs text-muted-foreground">
      <span className="tabular-nums">
        {total === 0 ? 0 : start + 1}–{start + count} of {total.toLocaleString()}
      </span>
      <Button
        variant="outline"
        size="icon"
        aria-label={`Previous page of ${noun}`}
        disabled={page === 0}
        onClick={() => onPage(page - 1)}
      >
        <ChevronLeft />
      </Button>
      <Button
        variant="outline"
        size="icon"
        aria-label={`Next page of ${noun}`}
        disabled={page === last}
        onClick={() => onPage(page + 1)}
      >
        <ChevronRight />
      </Button>
    </div>
  );
}

/**
 * Puts one page of a long list in the document. Browsers stall on thousands of rows. The filter
 * stands in for the browser's own search, which only sees the current page. A list that fits on
 * one page gets no controls.
 */
export function Paged<T>({
  items,
  noun,
  text,
  children,
}: {
  items: T[];
  noun: string;
  text: (item: T) => string;
  children: (page: T[]) => ReactNode;
}) {
  const [query, setQuery] = useState("");
  const [page, setPage] = useState(0);
  const top = useRef<HTMLDivElement>(null);

  if (items.length <= PAGE_SIZE) return children(items);

  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const found = items.filter((item) => {
    const haystack = text(item).toLowerCase();
    return words.every((word) => haystack.includes(word));
  });
  const last = Math.max(0, Math.ceil(found.length / PAGE_SIZE) - 1);
  // Removing items can leave the page number past the end.
  const current = Math.min(page, last);
  const start = current * PAGE_SIZE;
  const shown = found.slice(start, start + PAGE_SIZE);

  const pager = { noun, start, count: shown.length, total: found.length, page: current, last };

  return (
    <>
      <div ref={top} className="mb-2 flex flex-wrap items-center justify-between gap-2">
        <Input
          type="search"
          className="w-56"
          aria-label={`Find ${noun}`}
          placeholder={`Find ${noun}`}
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setPage(0);
          }}
        />
        <Pager {...pager} onPage={setPage} />
      </div>
      {found.length === 0 ? <Empty>No {noun} match.</Empty> : children(shown)}
      {last > 0 && (
        // Paging from the bottom would otherwise leave the reader at the end of the new page.
        <div className="mt-2 flex justify-end">
          <Pager
            {...pager}
            onPage={(next) => {
              setPage(next);
              top.current?.scrollIntoView?.();
            }}
          />
        </div>
      )}
    </>
  );
}

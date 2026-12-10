import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { BookOpen, CornerLeftUp, FileAudio, Folder, FolderPlus, X } from "lucide-react";
import { useState } from "react";

import { FolderPicker } from "@/components/library/folder-picker";
import { Button } from "@/components/ui/button";
import { Badge, Empty, ErrorNote, Loading } from "@/components/ui/layout";
import { api, type BrowseEntry } from "@/lib/api";
import { canPickNatively, pickFolder } from "@/lib/desktop";
import { formatBytes } from "@/lib/utils";

const icons = { directory: Folder, audio: FileAudio, book: BookOpen };

const kindOf = (entry: BrowseEntry) => (entry.kind === "book" ? "book" : "audio");

export function Importer() {
  const client = useQueryClient();
  const roots = useQuery({ queryKey: ["library", "roots"], queryFn: api.libraryRoots });
  // The folders entered below a library folder; empty shows the library folders.
  const [trail, setTrail] = useState<string[]>([]);
  const [picking, setPicking] = useState(false);
  const [copy, setCopy] = useState(false);
  const [chosen, setChosen] = useState<string[]>([]);
  const path = trail.at(-1) ?? null;
  const listing = useQuery({
    queryKey: ["library", "browse", path],
    queryFn: () => api.browse(path ?? ""),
    enabled: path !== null,
  });
  const submit = useMutation({
    mutationFn: async (entries: BrowseEntry[]) => {
      for (const entry of entries) {
        await api.importItem({ kind: kindOf(entry), path: entry.path, copy });
      }
    },
    onSuccess: () => setChosen([]),
    onSettled: () => client.invalidateQueries({ queryKey: ["jobs"] }),
  });
  // In the desktop app the system's own folder dialog replaces the folder walker.
  const addNative = useMutation({
    mutationFn: async () => {
      const folder = await pickFolder();
      if (folder) await api.addRoot(folder);
    },
    onSettled: () => client.invalidateQueries({ queryKey: ["library"] }),
  });
  const remove = useMutation({
    mutationFn: api.removeRoot,
    onSettled: () => client.invalidateQueries({ queryKey: ["library"] }),
  });

  const files = (listing.data ?? []).filter((e) => e.kind !== "directory" && !e.imported);
  const selected = files.filter((e) => chosen.includes(e.path));
  const open = (next: string[]) => {
    setTrail(next);
    setChosen([]);
  };

  return (
    <div className="space-y-3">
      <ErrorNote error={roots.error ?? listing.error ?? submit.error ?? remove.error} />
      {roots.data?.roots.length === 0 && (
        <p className="text-sm text-muted-foreground">
          Start by adding the folder that holds your audiobooks or ebooks.
        </p>
      )}
      {roots.data && !roots.data.can_edit && (
        <p className="text-sm text-muted-foreground">
          Network access is on, so folders are added in{" "}
          <code className="break-all">{roots.data.config_file}</code>.
        </p>
      )}

      {path === null ? (
        <>
          <ul className="min-w-0 space-y-1">
            {roots.data?.roots.map((root) => (
              <li key={root} className="flex items-center gap-1">
                <Button
                  variant="ghost"
                  size="sm"
                  className="min-w-0 flex-1 justify-start"
                  title={root}
                  onClick={() => open([root])}
                >
                  <Folder />
                  <span className="truncate">{root}</span>
                </Button>
                {roots.data.removable.includes(root) && (
                  <Button
                    variant="ghost"
                    size="icon"
                    aria-label={`Stop listing ${root}`}
                    title="Stop listing this folder. Nothing is deleted."
                    onClick={() => remove.mutate(root)}
                  >
                    <X />
                  </Button>
                )}
              </li>
            ))}
          </ul>
          {roots.data?.can_edit &&
            (picking ? (
              <FolderPicker onDone={() => setPicking(false)} />
            ) : (
              <div className="flex flex-wrap gap-2">
                <Button
                  variant="outline"
                  size="sm"
                  disabled={addNative.isPending}
                  onClick={() => (canPickNatively() ? addNative.mutate() : setPicking(true))}
                >
                  <FolderPlus /> Add folder
                </Button>
                <ErrorNote error={addNative.error} />
              </div>
            ))}
        </>
      ) : (
        <>
          <div className="flex items-center gap-2">
            <Button variant="outline" size="sm" onClick={() => open(trail.slice(0, -1))}>
              <CornerLeftUp /> Up
            </Button>
            <span className="min-w-0 truncate text-xs text-muted-foreground" title={path}>
              {path}
            </span>
          </div>
          {!listing.data && !listing.error && <Loading />}
          {listing.data?.length === 0 && <Empty>No audiobooks or ebooks here.</Empty>}
          {files.length > 0 && (
            <label className="flex items-center gap-2 text-sm">
              <input
                type="checkbox"
                checked={selected.length === files.length}
                onChange={(e) => setChosen(e.target.checked ? files.map((f) => f.path) : [])}
              />
              Select all new files ({files.length})
            </label>
          )}
          <ul className="max-h-96 divide-y divide-border overflow-y-auto">
            {listing.data?.map((entry) => {
              const Icon = icons[entry.kind];
              return (
                <li key={entry.path} className="flex items-center gap-2 py-1.5 text-sm">
                  {entry.kind !== "directory" && (
                    <input
                      type="checkbox"
                      aria-label={`Select ${entry.name}`}
                      disabled={entry.imported}
                      checked={chosen.includes(entry.path)}
                      onChange={(e) =>
                        setChosen((now) =>
                          e.target.checked ? [...now, entry.path] : now.filter((p) => p !== entry.path),
                        )
                      }
                    />
                  )}
                  <Icon className="size-4 shrink-0 text-muted-foreground" aria-hidden />
                  {entry.kind === "directory" ? (
                    <button
                      type="button"
                      className="min-w-0 flex-1 cursor-pointer truncate text-left hover:underline"
                      onClick={() => open([...trail, entry.path])}
                    >
                      {entry.name}
                    </button>
                  ) : (
                    <span className="min-w-0 flex-1 truncate" title={entry.name}>
                      {entry.name}
                    </span>
                  )}
                  {entry.size_bytes !== null && (
                    <span className="shrink-0 text-xs text-muted-foreground">
                      {formatBytes(entry.size_bytes)}
                    </span>
                  )}
                  {entry.imported && <Badge tone="success">in library</Badge>}
                  {entry.kind === "directory" && (
                    <Button
                      variant="outline"
                      size="sm"
                      disabled={submit.isPending}
                      aria-label={`Import folder as one audiobook: ${entry.name}`}
                      title="All the audio in this folder becomes one audiobook"
                      onClick={() => submit.mutate([entry])}
                    >
                      As one book
                    </Button>
                  )}
                </li>
              );
            })}
          </ul>
          <label className="flex items-center gap-2 text-sm">
            <input type="checkbox" checked={copy} onChange={(e) => setCopy(e.target.checked)} />
            Copy into the NarratorForge library (otherwise files stay where they are)
          </label>
          <Button disabled={selected.length === 0 || submit.isPending} onClick={() => submit.mutate(selected)}>
            Import {selected.length || ""} selected
          </Button>
        </>
      )}
    </div>
  );
}

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { CornerLeftUp, Folder } from "lucide-react";
import { useState } from "react";

import { Button } from "@/components/ui/button";
import { Empty, ErrorNote, Loading } from "@/components/ui/layout";
import { api } from "@/lib/api";

/** Walks this computer's folders and adds one to the library folders. */
export function FolderPicker({ onDone }: { onDone: () => void }) {
  const client = useQueryClient();
  // The folders entered so far; empty means the starting places.
  const [trail, setTrail] = useState<string[]>([]);
  const path = trail.at(-1) ?? "";
  const folders = useQuery({ queryKey: ["folders", path], queryFn: () => api.folders(path) });
  const add = useMutation({
    mutationFn: () => api.addRoot(path),
    onSuccess: async () => {
      await client.invalidateQueries({ queryKey: ["library"] });
      onDone();
    },
  });

  return (
    <div className="space-y-3 rounded-lg border border-border p-3">
      <div className="flex items-center gap-2">
        <Button variant="outline" size="sm" disabled={!path} onClick={() => setTrail(trail.slice(0, -1))}>
          <CornerLeftUp /> Up
        </Button>
        <span className="min-w-0 flex-1 truncate text-xs text-muted-foreground" title={path}>
          {path || "This computer"}
        </span>
      </div>
      <ErrorNote error={folders.error ?? add.error} />
      {!folders.data && !folders.error && <Loading />}
      {folders.data?.length === 0 && <Empty>No folders inside this one.</Empty>}
      <ul className="max-h-64 overflow-y-auto">
        {folders.data?.map((folder) => (
          <li key={folder.path}>
            <Button
              variant="ghost"
              size="sm"
              className="w-full justify-start"
              onClick={() => setTrail([...trail, folder.path])}
            >
              <Folder />
              <span className="truncate">{folder.name}</span>
            </Button>
          </li>
        ))}
      </ul>
      <div className="flex gap-2">
        <Button size="sm" disabled={!path || add.isPending} onClick={() => add.mutate()}>
          Use this folder
        </Button>
        <Button variant="ghost" size="sm" onClick={onDone}>
          Cancel
        </Button>
      </div>
    </div>
  );
}

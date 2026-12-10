import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Copy, Plus, Trash2 } from "lucide-react";
import { useState } from "react";

import { Button } from "@/components/ui/button";
import { Field, Input } from "@/components/ui/field";
import { Badge, Card, Empty, ErrorNote, Loading, Meter } from "@/components/ui/layout";
import { api, type GpuNode } from "@/lib/api";
import { formatMib, formatTime } from "@/lib/utils";

const KINDS: Record<string, string> = {
  "voxcpm2-native": "Speech (official runtime)",
  "voxcpm2-nanovllm": "Speech (Nano-vLLM)",
  transcription: "Transcription",
  "voxcpm-training": "Voice training",
};

function NodeRow({ node, using }: { node: GpuNode; using: string | null }) {
  const client = useQueryClient();
  const remove = useMutation({
    mutationFn: () => api.removeNode(node.id),
    onSuccess: () => client.invalidateQueries({ queryKey: ["nodes"] }),
  });
  const problems = node.workers.filter((w) => w.problem);
  return (
    <li className="space-y-2 py-3">
      <div className="flex flex-wrap items-center gap-2">
        <span className="font-medium">{node.name}</span>
        {node.connected ? <Badge tone="success">connected</Badge> : <Badge>not connected</Badge>}
        {using === node.name && <Badge tone="primary">GPU work runs here</Badge>}
        {node.sessions > 0 && (
          <Badge tone="warning">
            {node.sessions} worker{node.sessions === 1 ? "" : "s"} running
          </Badge>
        )}
        <Button
          variant="ghost"
          size="sm"
          className="ml-auto"
          aria-label={`Remove ${node.name}`}
          disabled={remove.isPending}
          onClick={() => {
            if (window.confirm(`Remove ${node.name}? Its token stops working at once.`)) remove.mutate();
          }}
        >
          <Trash2 /> Remove
        </Button>
      </div>
      {node.connected && node.gpu && (
        <div>
          <p className="mb-1 text-xs text-muted-foreground">
            {node.gpu.name}: {formatMib(node.gpu.free_mib)} free of {formatMib(node.gpu.total_mib)}
          </p>
          <Meter
            label={`Memory in use on ${node.name}`}
            value={node.gpu.total_mib - node.gpu.free_mib}
            max={node.gpu.total_mib}
          />
        </div>
      )}
      {!node.connected && (
        <p className="text-xs text-muted-foreground">
          {node.last_seen_at ? `Last seen ${formatTime(node.last_seen_at)}.` : "Not connected yet."}
        </p>
      )}
      {problems.length > 0 && (
        <ul className="space-y-1 text-xs text-warning">
          {problems.map((w) => (
            <li key={w.kind}>
              {KINDS[w.kind] ?? w.kind}: {w.problem}
            </li>
          ))}
        </ul>
      )}
      <ErrorNote error={remove.error} />
    </li>
  );
}

function Copyable({ label, text }: { label: string; text: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <div>
      <p className="mb-1 text-xs font-medium">{label}</p>
      <div className="flex items-start gap-2">
        <code className="min-w-0 flex-1 break-all rounded-lg bg-muted px-3 py-2 text-xs">{text}</code>
        <Button
          variant="outline"
          size="icon"
          aria-label={`Copy ${label.toLowerCase()}`}
          onClick={() => {
            void navigator.clipboard?.writeText(text).then(() => setCopied(true));
          }}
        >
          <Copy />
        </Button>
      </div>
      {copied && (
        <p role="status" className="mt-1 text-xs text-success">
          Copied.
        </p>
      )}
    </div>
  );
}

/** What to do on the computer that lends its GPU. Shown once, with its token. */
function Instructions({ name, token }: { name: string; token: string }) {
  const address = window.location.origin;
  return (
    <div className="space-y-3 rounded-lg border border-primary/40 bg-primary/5 p-4 text-sm">
      <p className="font-medium">Added {name}. Copy its token now: it is not shown again.</p>
      <Copyable label="Token" text={token} />
      <p>
        On that computer, in the NarratorForge desktop app, open the tray icon's menu, choose{" "}
        <em>Choose where it runs or lend this GPU</em>, and paste this server's address and the token.
        Or run NarratorForge there from a terminal:
      </p>
      <Copyable
        label="PowerShell"
        text={`$env:NARRATORFORGE_NODE_TOKEN = "${token}"; narratorforge node --hub ${address}`}
      />
      <Copyable label="Linux or macOS" text={`NARRATORFORGE_NODE_TOKEN=${token} narratorforge node --hub ${address}`} />
      <p className="text-xs text-muted-foreground">
        Use an address that computer can reach: if this page is open as localhost, use this server's
        network name or IP address instead. The computer needs the models downloaded and the same
        NarratorForge version.
      </p>
    </div>
  );
}

export function GpuNodes() {
  const client = useQueryClient();
  const nodes = useQuery({ queryKey: ["nodes"], queryFn: api.nodes, refetchInterval: 5000 });
  const [name, setName] = useState("");
  const add = useMutation({
    mutationFn: api.addNode,
    onSuccess: () => {
      setName("");
      void client.invalidateQueries({ queryKey: ["nodes"] });
    },
  });
  return (
    <Card title="GPU nodes">
      <p className="mb-3 text-sm text-muted-foreground">
        Other computers can lend this server their graphics card: speech, transcription and voice
        training then run there, while the library and jobs stay here. The node connects to this
        server, so it can sit behind a home router.
      </p>
      <ErrorNote error={nodes.error} />
      {nodes.isPending && <Loading />}
      {nodes.data &&
        (nodes.data.nodes.length === 0 ? (
          <Empty>No GPU nodes yet.</Empty>
        ) : (
          <ul className="divide-y divide-border">
            {nodes.data.nodes.map((node) => (
              <NodeRow key={node.id} node={node} using={nodes.data.using} />
            ))}
          </ul>
        ))}
      <form
        className="mt-4 flex items-end gap-2"
        onSubmit={(event) => {
          event.preventDefault();
          if (name.trim()) add.mutate(name.trim());
        }}
      >
        <div className="min-w-0 flex-1">
          <Field label="Add a computer">
            {(a11y) => (
              <Input
                {...a11y}
                placeholder="Gaming PC"
                value={name}
                maxLength={60}
                onChange={(e) => setName(e.target.value)}
              />
            )}
          </Field>
        </div>
        <Button type="submit" disabled={add.isPending || !name.trim()}>
          <Plus /> Add
        </Button>
      </form>
      <ErrorNote error={add.error} />
      {add.data && <Instructions name={add.data.node.name} token={add.data.token} />}
    </Card>
  );
}

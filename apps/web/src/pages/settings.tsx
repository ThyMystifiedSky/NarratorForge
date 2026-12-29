import { zodResolver } from "@hookform/resolvers/zod";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useForm, type UseFormReturn } from "react-hook-form";
import { z } from "zod";

import { Button } from "@/components/ui/button";
import { Field, Input, Select } from "@/components/ui/field";
import { Card, ErrorNote, Loading, PageHeader } from "@/components/ui/layout";
import { api, type RuntimeSettings } from "@/lib/api";
import { useTheme, type Theme } from "@/lib/theme";

const whole = (max: number) =>
  z.number({ error: "Enter a number." }).int("Whole numbers only.").min(0).max(max);

const schema = z.object({
  idle_unload_seconds: whole(86_400),
  vram_safety_margin_mib: whole(16_384),
  default_cfg_value: z.number({ error: "Enter a number." }).min(1).max(5),
  default_inference_timesteps: z.number({ error: "Enter a number." }).int().min(4).max(50),
  verify_speech: z.boolean(),
  max_regenerations: whole(5),
  llm_url: z.string().trim().regex(/^https?:\/\//, "Start with http:// or https://."),
  llm_model: z.string().trim(),
  llm_allow_remote: z.boolean(),
  gpu_target: z.string().trim().min(1),
});

type NumberSetting = Exclude<
  keyof RuntimeSettings,
  "verify_speech" | "llm_url" | "llm_model" | "llm_allow_remote" | "gpu_target"
>;

const fields: { name: NumberSetting; label: string; hint: string; step: string }[] = [
  {
    name: "idle_unload_seconds",
    label: "Unload the idle model after (seconds)",
    hint: "0 keeps it in VRAM until you unload it.",
    step: "1",
  },
  {
    name: "vram_safety_margin_mib",
    label: "VRAM safety margin (MiB)",
    hint: "Extra free memory required before a GPU job starts.",
    step: "1",
  },
  {
    name: "default_cfg_value",
    label: "Guidance scale (CFG)",
    hint: "VoxCPM2 default is 2.0.",
    step: "0.1",
  },
  {
    name: "default_inference_timesteps",
    label: "Diffusion steps",
    hint: "VoxCPM2 default is 10.",
    step: "1",
  },
  {
    name: "max_regenerations",
    label: "Retakes before flagging a clip",
    hint: "Used when a clip's words do not match its text. At most 5.",
    step: "1",
  },
];

function LanguageModelFields({ form }: { form: UseFormReturn<RuntimeSettings> }) {
  // Asks the saved server, so a new address lists its models after saving.
  const llm = useQuery({ queryKey: ["llm"], queryFn: api.llm });
  return (
    <fieldset className="space-y-4 border-t border-border pt-4">
      <legend className="text-sm font-semibold">Language model for characters</legend>
      <Field
        label="Server address"
        hint="Any OpenAI-compatible server. Ollama's default is http://127.0.0.1:11434/v1."
        error={form.formState.errors.llm_url?.message}
      >
        {(a11y) => <Input {...a11y} {...form.register("llm_url")} />}
      </Field>
      <Field
        label="Model"
        hint={
          llm.data?.error ??
          (llm.data?.models.length ? `Offered: ${llm.data.models.join(", ")}` : "A name the server knows.")
        }
      >
        {(a11y) => <Input list="llm-models" {...a11y} {...form.register("llm_model")} />}
      </Field>
      <datalist id="llm-models">
        {llm.data?.models.map((model) => <option key={model} value={model} />)}
      </datalist>
      <label className="flex items-start gap-3 text-sm">
        <input type="checkbox" className="mt-1" {...form.register("llm_allow_remote")} />
        <span>
          <span className="block font-medium">Allow another computer to receive book text</span>
          <span className="text-xs text-muted-foreground">
            Needed only when the address above is not this computer. Text of the books you analyze
            is sent there.
          </span>
        </span>
      </label>
    </fieldset>
  );
}

function GpuTargetField({ form }: { form: UseFormReturn<RuntimeSettings> }) {
  const nodes = useQuery({ queryKey: ["nodes"], queryFn: api.nodes });
  const current = form.watch("gpu_target");
  const names = nodes.data?.nodes.map((n) => n.name) ?? [];
  const special = ["auto", "local"];
  const listed = special.includes(current) || names.includes(current) ? names : [...names, current];
  return (
    <Field
      label="Where GPU work runs"
      hint={
        nodes.data?.using
          ? `Speech, transcription and training run on ${nodes.data.using}. GPU nodes are on the Hardware page.`
          : "On this computer now. Add GPU nodes on the Hardware page."
      }
    >
      {(a11y) => (
        <Select {...a11y} {...form.register("gpu_target")}>
          <option value="auto">A connected GPU node, otherwise this computer</option>
          <option value="local">Always this computer</option>
          {listed.map((name) => (
            <option key={name} value={name}>
              Only {name}
            </option>
          ))}
        </Select>
      )}
    </Field>
  );
}

function SettingsForm({ settings }: { settings: RuntimeSettings }) {
  const client = useQueryClient();
  const form = useForm<RuntimeSettings>({ resolver: zodResolver(schema), defaultValues: settings });
  const save = useMutation({
    mutationFn: api.saveSettings,
    onSuccess: (saved) => {
      client.setQueryData(["settings"], saved);
      void client.invalidateQueries({ queryKey: ["llm"] });
      void client.invalidateQueries({ queryKey: ["nodes"] });
      void client.invalidateQueries({ queryKey: ["providers"] });
      form.reset(saved);
    },
  });
  return (
    <form className="space-y-4" noValidate onSubmit={form.handleSubmit((v) => save.mutate(v))}>
      <label className="flex items-start gap-3 text-sm">
        <input type="checkbox" className="mt-1" {...form.register("verify_speech")} />
        <span>
          <span className="block font-medium">Check generated words</span>
          <span className="text-xs text-muted-foreground">
            Transcribes each clip and regenerates it when words were added or lost. Needs the
            transcription model.
          </span>
        </span>
      </label>
      <GpuTargetField form={form} />
      {fields.map((field) => (
        <Field
          key={field.name}
          label={field.label}
          hint={field.hint}
          error={form.formState.errors[field.name]?.message}
        >
          {(a11y) => (
            <Input
              type="number"
              step={field.step}
              {...a11y}
              {...form.register(field.name, { valueAsNumber: true })}
            />
          )}
        </Field>
      ))}
      <LanguageModelFields form={form} />
      <ErrorNote error={save.error} />
      <div className="flex items-center gap-3">
        <Button type="submit" disabled={save.isPending || !form.formState.isDirty}>
          Save settings
        </Button>
        <span role="status" className="text-sm text-success">
          {save.isSuccess && !form.formState.isDirty ? "Saved." : ""}
        </span>
      </div>
    </form>
  );
}

export default function SettingsPage() {
  const settings = useQuery({ queryKey: ["settings"], queryFn: api.settings });
  const system = useQuery({ queryKey: ["system"], queryFn: api.system });
  const { theme, setTheme } = useTheme();
  return (
    <>
      <PageHeader title="Settings" description="Preferences are stored on this machine." />
      <div className="grid gap-4 xl:grid-cols-2">
        <Card title="Generation and resources">
          <ErrorNote error={settings.error} />
          {settings.data ? <SettingsForm settings={settings.data} /> : !settings.error && <Loading />}
        </Card>
        <div className="space-y-4">
          <Card title="Appearance">
            <Field label="Theme">
              {(a11y) => (
                <Select {...a11y} value={theme} onChange={(e) => setTheme(e.target.value as Theme)}>
                  <option value="system">Follow system</option>
                  <option value="light">Light</option>
                  <option value="dark">Dark</option>
                </Select>
              )}
            </Field>
          </Card>
          <Card title="Storage">
            <dl className="space-y-2 text-sm">
              <dt className="font-medium">Data directory</dt>
              <dd className="break-all text-muted-foreground">{system.data?.data_dir ?? "–"}</dd>
              <dt className="font-medium">Managed models</dt>
              <dd className="break-all text-muted-foreground">{system.data?.models_dir ?? "–"}</dd>
            </dl>
            <p className="mt-3 text-xs text-muted-foreground">
              Change these with command-line flags, environment variables or config.toml, then restart.
            </p>
          </Card>
        </div>
      </div>
    </>
  );
}

import {
  Activity,
  AudioLines,
  BookOpen,
  Boxes,
  Cpu,
  Database,
  Drama,
  GraduationCap,
  LayoutDashboard,
  Library,
  ListChecks,
  Mic,
  Rows3,
  Settings,
  Clapperboard,
  type LucideIcon,
} from "lucide-react";

export interface NavItem {
  path: string;
  label: string;
  icon: LucideIcon;
  /** Set for features that do not exist yet. */
  planned?: { phase: number; summary: string };
}

export const navigation: NavItem[] = [
  { path: "/", label: "Dashboard", icon: LayoutDashboard },
  {
    path: "/library",
    label: "Audiobook library",
    icon: Library,
    planned: { phase: 3, summary: "Import authorized audiobooks and ebooks without altering the originals." },
  },
  {
    path: "/series",
    label: "Book series",
    icon: BookOpen,
    planned: { phase: 5, summary: "Group books so characters and pronunciation carry across them." },
  },
  {
    path: "/narrators",
    label: "Narrators",
    icon: Mic,
    planned: { phase: 5, summary: "Persistent narrator voice and style profiles, with recorded consent." },
  },
  {
    path: "/characters",
    label: "Characters",
    icon: Drama,
    planned: { phase: 5, summary: "Character profiles, aliases, reference samples and corrections." },
  },
  {
    path: "/alignment",
    label: "Alignment editor",
    icon: Rows3,
    planned: { phase: 3, summary: "Review how ebook text lines up with the recording." },
  },
  {
    path: "/datasets",
    label: "Datasets",
    icon: Database,
    planned: { phase: 3, summary: "Versioned training datasets built from your recordings." },
  },
  {
    path: "/training",
    label: "Training studio",
    icon: GraduationCap,
    planned: { phase: 4, summary: "LoRA fine-tuning of VoxCPM2 with checkpoints and comparisons." },
  },
  { path: "/models", label: "Model manager", icon: Boxes },
  { path: "/speech", label: "Speech lab", icon: AudioLines },
  {
    path: "/production",
    label: "Production studio",
    icon: Clapperboard,
    planned: { phase: 6, summary: "Turn a new ebook into a chaptered audiobook." },
  },
  {
    path: "/quality",
    label: "Quality review",
    icon: ListChecks,
    planned: { phase: 6, summary: "Catch skipped, repeated or invented words and compare takes." },
  },
  { path: "/jobs", label: "Job queue", icon: Activity },
  { path: "/hardware", label: "Hardware", icon: Cpu },
  { path: "/settings", label: "Settings", icon: Settings },
];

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
  /** The heading it is listed under; the first entry has none. */
  section?: string;
}

/** Grouped by what a person is trying to do, in the order they usually do it. */
export const navigation: NavItem[] = [
  { path: "/", label: "Dashboard", icon: LayoutDashboard },
  { path: "/library", label: "Audiobook library", icon: Library, section: "Books" },
  { path: "/series", label: "Book series", icon: BookOpen, section: "Books" },
  { path: "/characters", label: "Characters", icon: Drama, section: "Books" },
  { path: "/production", label: "Production studio", icon: Clapperboard, section: "Make an audiobook" },
  { path: "/quality", label: "Quality review", icon: ListChecks, section: "Make an audiobook" },
  { path: "/narrators", label: "Narrators", icon: Mic, section: "Train a voice" },
  { path: "/datasets", label: "Datasets", icon: Database, section: "Train a voice" },
  { path: "/alignment", label: "Alignment editor", icon: Rows3, section: "Train a voice" },
  { path: "/training", label: "Training studio", icon: GraduationCap, section: "Train a voice" },
  { path: "/speech", label: "Speech lab", icon: AudioLines, section: "Tools" },
  { path: "/models", label: "Model manager", icon: Boxes, section: "Tools" },
  { path: "/jobs", label: "Job queue", icon: Activity, section: "Tools" },
  { path: "/hardware", label: "Hardware", icon: Cpu, section: "Tools" },
  { path: "/settings", label: "Settings", icon: Settings, section: "Tools" },
];

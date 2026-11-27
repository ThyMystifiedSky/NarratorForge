import { Pause, Play } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import WaveSurfer from "wavesurfer.js";

import { Button } from "@/components/ui/button";
import { useTheme } from "@/lib/theme";

export default function Waveform({ url, label }: { url: string; label: string }) {
  const container = useRef<HTMLDivElement>(null);
  const player = useRef<WaveSurfer | null>(null);
  const [playing, setPlaying] = useState(false);
  const [failed, setFailed] = useState(false);
  const theme = useTheme((state) => state.theme);

  useEffect(() => {
    if (!container.current) return;
    const style = getComputedStyle(document.documentElement);
    const wave = WaveSurfer.create({
      container: container.current,
      url,
      height: 56,
      barWidth: 2,
      barGap: 1,
      waveColor: style.getPropertyValue("--wave").trim(),
      progressColor: style.getPropertyValue("--primary").trim(),
    });
    wave.on("play", () => setPlaying(true));
    wave.on("pause", () => setPlaying(false));
    wave.on("error", () => setFailed(true));
    player.current = wave;
    return () => {
      player.current = null;
      wave.destroy();
    };
  }, [url, theme]);

  return (
    <div className="flex items-center gap-3">
      <Button
        variant="outline"
        size="icon"
        aria-label={`${playing ? "Pause" : "Play"} ${label}`}
        onClick={() => void player.current?.playPause()}
      >
        {playing ? <Pause /> : <Play />}
      </Button>
      <div ref={container} className="min-w-0 flex-1" />
      {failed && <span className="text-xs text-danger">Audio could not be loaded.</span>}
      <a className="text-xs text-primary underline" href={url} download>
        WAV
      </a>
    </div>
  );
}

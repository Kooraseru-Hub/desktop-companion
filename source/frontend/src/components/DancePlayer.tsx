import { Music, Pause, Play, Plus, Square, Trash2, Volume2 } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { Slider } from "@/components/ui/slider";
import type { DanceCommand, DancePlayback, ManagedCharacter, ModelProvider, Overrides } from "@/runtime/client";

function formatTime(seconds: number) {
  const whole = Math.max(0, Math.floor(seconds));
  const mins = Math.floor(whole / 60);
  const secs = whole % 60;
  return `${mins}:${secs.toString().padStart(2, "0")}`;
}

function danceLabel(path: string, names?: Record<string, string>) {
  if (names?.[path]) return names[path];
  const parts = path.split(/[/\\]/);
  const file = parts.at(-1);
  if ((file === "source.vrma" || file === "source.vmd") && parts.length > 1) {
    return parts.at(-2)?.replace(/[-_]+/g, " ") ?? file;
  }
  return (file ?? path).replace(/\.(?:vrma|vmd|dcmotion)$/i, "");
}

export function DancePlayer({
  character,
  dance,
  motionNames,
  motionProviders,
  pickMotionFiles,
  pickAudioFile,
  onAddDances,
  onSettings,
  onControl,
}: {
  character: ManagedCharacter;
  dance?: DancePlayback | null;
  motionNames?: Record<string, string>;
  motionProviders: ModelProvider[];
  pickMotionFiles?: (provider: ModelProvider, title: string) => Promise<string[] | null>;
  pickAudioFile?: () => Promise<string | null>;
  onAddDances: (clips: string[]) => void;
  onSettings: (next: Overrides) => void;
  onControl: (command: DanceCommand) => void;
}) {
  const clips = character.settings.dancePlaylist.clips;
  const [selectedClip, setSelectedClip] = useState<string>(clips[0] ?? "");
  const [nowMs, setNowMs] = useState(() => Date.now());

  const activeForCharacter = dance && dance.characterId === character.id ? dance : undefined;
  const activeClip = activeForCharacter?.clip ?? (clips.includes(selectedClip) ? selectedClip : clips[0] ?? "");
  const stoppedClipRef = useRef<string | null>(null);

  useEffect(() => {
    if (!activeForCharacter?.playing) {
      stoppedClipRef.current = null;
      return;
    }
    const timer = window.setInterval(() => setNowMs(Date.now()), 250);
    return () => window.clearInterval(timer);
  }, [activeForCharacter?.playing]);

  const currentPosition = activeForCharacter
    ? activeForCharacter.playing
      ? Math.min(
          activeForCharacter.durationSeconds,
          activeForCharacter.positionSeconds + Math.max(0, nowMs - activeForCharacter.updatedUnixMs) / 1000,
        )
      : activeForCharacter.positionSeconds
    : 0;

  useEffect(() => {
    if (
      activeForCharacter?.playing &&
      activeForCharacter.durationSeconds > 0 &&
      currentPosition >= activeForCharacter.durationSeconds &&
      stoppedClipRef.current !== `${activeForCharacter.clip}:${activeForCharacter.updatedUnixMs}`
    ) {
      stoppedClipRef.current = `${activeForCharacter.clip}:${activeForCharacter.updatedUnixMs}`;
      onControl({ type: "stop" });
    }
  }, [activeForCharacter, currentPosition, onControl]);

  async function importDance() {
    if (!pickMotionFiles || motionProviders.length === 0) return;
    const merged: ModelProvider = {
      id: "dance-import",
      name: "Dance motions",
      extensions: Array.from(new Set(motionProviders.flatMap((provider) => provider.extensions))),
    };
    const picked = await pickMotionFiles(merged, "Import dance motion (.vmd, .vrma)");
    if (!picked || picked.length === 0) return;
    const next = [...clips, ...picked.filter((item) => !clips.includes(item))];
    onAddDances(next);
    setSelectedClip(picked[0]);
  }

  async function attachAudio() {
    if (!pickAudioFile || !activeClip) return;
    const picked = await pickAudioFile();
    if (picked) {
      onControl({ type: "pairAudio", clip: activeClip, audioPath: picked });
    }
  }

  return (
    <div className="grid gap-3 p-3">
      <section className="grid gap-2 rounded-sm border border-border bg-card p-3">
        <div className="flex items-center justify-between gap-2">
          <div className="flex min-w-0 items-center gap-2">
            <Music size={16} className="shrink-0 text-muted-foreground" aria-hidden="true" />
            <span className="truncate font-medium">
              {activeClip ? danceLabel(activeClip, motionNames) : "No dance selected"}
            </span>
          </div>
          {activeForCharacter && (
            <span className="shrink-0 font-mono text-xs text-muted-foreground">
              {formatTime(currentPosition)} / {formatTime(activeForCharacter.durationSeconds)}
            </span>
          )}
        </div>

        {activeForCharacter && (
          <Slider
            aria-label="Dance timeline"
            min={0}
            max={Math.max(0.1, activeForCharacter.durationSeconds)}
            step={0.1}
            value={currentPosition}
            onChange={(seconds) => onControl({ type: "seek", seconds })}
            className="w-full"
          />
        )}

        <div className="flex flex-wrap items-center gap-2">
          {!activeForCharacter ? (
            <Button
              type="button"
              variant="outline"
              disabled={!activeClip}
              onClick={() => activeClip && onControl({ type: "play", clip: activeClip })}
            >
              <Play size={14} aria-hidden="true" /> Play
            </Button>
          ) : activeForCharacter.playing ? (
            <Button type="button" variant="outline" onClick={() => onControl({ type: "pause" })}>
              <Pause size={14} aria-hidden="true" /> Pause
            </Button>
          ) : (
            <Button type="button" variant="outline" onClick={() => onControl({ type: "resume" })}>
              <Play size={14} aria-hidden="true" /> Resume
            </Button>
          )}
          <Button
            type="button"
            variant="ghost"
            disabled={!activeForCharacter}
            onClick={() => onControl({ type: "stop" })}
          >
            <Square size={14} aria-hidden="true" /> Stop
          </Button>
          {activeClip && pickAudioFile && (
            <Button type="button" variant="ghost" className="ml-auto" onClick={() => void attachAudio()}>
              {activeForCharacter?.hasAudio ? "Change audio" : "Attach audio"}
            </Button>
          )}
        </div>

        <div className="flex items-center gap-2 pt-1">
          <Volume2 size={14} className="shrink-0 text-muted-foreground" aria-hidden="true" />
          <Slider
            aria-label="Music volume"
            min={0}
            max={1}
            step={0.05}
            value={activeForCharacter?.volume ?? 0.8}
            onChange={(volume) => onControl({ type: "setVolume", volume })}
            className="w-32"
          />
          <span className="font-mono text-xs text-muted-foreground">
            {Math.round((activeForCharacter?.volume ?? 0.8) * 100)}%
          </span>
          {activeForCharacter && (
            <span className="ml-auto text-xs text-muted-foreground">
              {activeForCharacter.hasAudio ? "Audio synced" : "No audio paired"}
            </span>
          )}
        </div>
        <div className="flex flex-wrap items-center gap-3 border-t border-border pt-2 text-xs">
          <span className="text-muted-foreground">Axis lock</span>
          {(
            [
              ["X", "danceLockX"],
              ["Y", "danceLockY"],
              ["Z", "danceLockZ"],
            ] as const
          ).map(([axis, key]) => (
            <label key={key} className="flex cursor-pointer items-center gap-1.5 select-none">
              <input
                type="checkbox"
                checked={character.settings[key]}
                onChange={(event) => onSettings({ [key]: event.target.checked })}
              />
              <span>{axis}</span>
            </label>
          ))}
        </div>
      </section>

      <section className="grid gap-1">
        <div className="flex items-center justify-between px-1">
          <h2 className="panel-section-label px-0">Dances</h2>
          {pickMotionFiles && (
            <Button type="button" variant="ghost" className="h-7 px-2 text-xs" onClick={() => void importDance()}>
              <Plus size={14} aria-hidden="true" /> Import dance
            </Button>
          )}
        </div>
        {clips.length > 0 ? (
          <ul className="divide-y divide-border rounded-sm border border-border">
            {clips.map((clip) => {
              const selected = clip === activeClip;
              return (
                <li key={clip} className="flex items-center gap-1 px-2 py-1">
                  <Button
                    type="button"
                    variant="ghost"
                    className={`min-w-0 flex-1 justify-start rounded-none ${selected ? "font-medium text-foreground" : "text-muted-foreground"}`}
                    onClick={() => {
                      setSelectedClip(clip);
                      onControl({ type: "play", clip });
                    }}
                  >
                    <Play size={12} aria-hidden="true" className="shrink-0" />
                    <span className="truncate">{danceLabel(clip, motionNames)}</span>
                  </Button>
                  <Button
                    type="button"
                    variant="ghost"
                    className="p-1"
                    aria-label={`Remove ${danceLabel(clip, motionNames)}`}
                    onClick={() => onAddDances(clips.filter((item) => item !== clip))}
                  >
                    <Trash2 size={14} aria-hidden="true" />
                  </Button>
                </li>
              );
            })}
          </ul>
        ) : (
          <p className="px-1 py-2 text-xs text-muted-foreground">
            Import a .vmd or .vrma dance file (sibling audio like wav.wav is paired automatically).
          </p>
        )}
      </section>
    </div>
  );
}

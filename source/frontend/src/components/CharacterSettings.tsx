import { ChevronRight, Clapperboard, Ellipsis, Lock, Plus, Trash2 } from "lucide-react";
import { useState, type ComponentProps } from "react";
import { Button } from "@/components/ui/button";
import { Select } from "@/components/ui/select";
import { Slider } from "@/components/ui/slider";
import { Switch } from "@/components/ui/switch";
import { bundledClips } from "@/runtime/client";
import type { CharacterSettings as Settings, LightingTechnology, ManagedCharacter, ManagementClient, ModelProvider, Overrides, Playlist, SharedSettings, WanderMode } from "@/runtime/client";

const row = "flex min-h-9 items-center justify-between gap-2 border-b border-border px-3 py-1";
const heading = "panel-section-label";
const control = "min-w-0 rounded-sm border border-border bg-button px-1.5 py-0.5 text-button-text focus-visible:outline-2 focus-visible:outline-ring disabled:opacity-50";

function ToggleRow({ label, checked, onCheckedChange }: {
  label: string;
} & Pick<ComponentProps<typeof Switch>, "checked" | "onCheckedChange">) {
  return (
    <label className={row}>
      {label}
      <Switch checked={checked} onCheckedChange={onCheckedChange} />
    </label>
  );
}

function NumberRow({ label, value, min, max, step = 1, disabled, onChange }: {
  label: string;
  value: number;
  min: number;
  max: number;
  step?: number;
  disabled?: boolean;
  onChange: (value: number) => void;
}) {
  return (
    <label className={row}>
      {label}
      <input
        key={value}
        type="number"
        min={min}
        max={max}
        step={step}
        disabled={disabled}
        defaultValue={value}
        className={`w-24 shrink-0 ${control}`}
        onBlur={({ currentTarget: input }) => {
          const next = input.validity.valid && input.value !== "" ? input.valueAsNumber : value;
          input.value = String(next);
          if (next !== value) onChange(next);
        }}
        onKeyDown={(event) => {
          if (event.key === "Enter") event.currentTarget.blur();
        }}
      />
    </label>
  );
}

interface Inheritance {
  overrides?: Overrides;
  onReset?: (key: keyof SharedSettings) => void;
}

function DefaultStatus({ setting, overrides, onReset }: Inheritance & { setting: keyof SharedSettings }) {
  if (overrides?.[setting] === undefined) return null;
  return (
    <div className="flex justify-end px-3 text-xs">
      <Button type="button" variant="ghost" className="px-1 py-0.5 text-xs" onClick={() => onReset?.(setting)}>
        Reset to defaults
      </Button>
    </div>
  );
}

function clipName(path: string, bundled?: { id: string; name: string }) {
  if (bundled?.id === path) return bundled.name;
  const parts = path.split(/[/\\]/);
  const file = parts.at(-1);
  if ((file === "source.vrma" || file === "source.vmd") && parts.length > 1) return parts.at(-2)?.replace(/[-_]+/g, " ") ?? file;
  return (file ?? path).replace(/\.(?:vrma|vmd|dcmotion)$/i, "");
}

export function CharacterSettings({ character, onSettings, onEnabled, openBehavior, openAnimations, openDance, openBeta, onResetPosition, openDebug, openDetails }: {
  character: ManagedCharacter;
  onSettings: (changes: Partial<Settings>) => void;
  onEnabled: (enabled: boolean) => void;
  openBehavior: () => void;
  openAnimations: () => void;
  openDance: () => void;
  openBeta: () => void;
  onResetPosition: () => void;
  openDebug: () => void;
  openDetails: () => void;
}) {
  return (
    <>
      <ToggleRow label="Enabled" checked={character.enabled} onCheckedChange={onEnabled} />
      <NumberRow label="Size (%)" value={character.settings.size} min={25} max={200} onChange={(size) => onSettings({ size })} />
      <h2 className={heading}>Character</h2>
      <NavigationRow label="Behavior" onClick={openBehavior} />
      <NavigationRow label="Animations" onClick={openAnimations} />
      <NavigationRow label="Dance Player" onClick={openDance} />
      <NavigationRow label="Beta features" onClick={openBeta} />
      <h2 className={heading}>Tools</h2>
      <div className={row}>
        <Button type="button" variant="outline" disabled={!character.enabled} onClick={onResetPosition}>
          Reset position
        </Button>
      </div>
      <NavigationRow label="Debug" onClick={openDebug} />
      <NavigationRow label="Character details" onClick={openDetails} />
    </>
  );
}

function NavigationRow({ label, onClick }: { label: string; onClick: () => void }) {
  return (
    <Button type="button" variant="ghost" className="panel-list-item mx-2 flex min-h-9 w-[calc(100%_-_1rem)] justify-between px-2 py-1 font-normal text-foreground" onClick={onClick}>
      {label} <ChevronRight size={14} aria-hidden="true" />
    </Button>
  );
}

const lightingLabels: Record<LightingTechnology, string> = {
  auto: "Model default",
  mtoon: "MToon (Cel-shaded)",
  pbr: "Standard PBR",
  unlit: "Unlit (Flat)",
};

export function CharacterBehavior({ settings, onSettings, lightingOptions, overrides, onReset }: {
  settings: SharedSettings;
  onSettings: (changes: Partial<Settings>) => void;
  lightingOptions?: LightingTechnology[];
} & Inheritance) {
  return (
    <>
      <h2 className={heading}>Behavior style</h2>
      <div className={row}>
        Preset
        <Select<Settings["behaviorProfile"]>
          label="Behavior preset"
          value={settings.behaviorProfile}
          onChange={(behaviorProfile) => onSettings({ behaviorProfile, behavior: behaviorProfile === "stationary" ? "idle" : "roam" })}
          className="w-36"
          options={[
            { value: "interactive", label: "Interactive" },
            { value: "ambient", label: "Ambient" },
            { value: "stationary", label: "Stationary" },
          ]}
        />
      </div>
      <DefaultStatus setting="behaviorProfile" overrides={overrides} onReset={onReset} />
      <p className="border-b border-border px-3 py-2 text-xs text-muted-foreground">
        {settings.behaviorProfile === "ambient"
          ? "Wanders less often and lets clicks pass through."
          : settings.behaviorProfile === "stationary"
            ? "Stays in place by default. You can still drag the character."
            : "Drag to reposition the character."}
      </p>
      <h2 className={heading}>Interactions</h2>
      <div className={row}>
        While hovering
        <Select<Settings["hoverBehavior"]>
          label="While hovering"
          value={settings.hoverBehavior}
          onChange={(hoverBehavior) => onSettings({ hoverBehavior })}
          className="w-32"
          options={[{ value: "stop", label: "Stop" }, { value: "ignore", label: "Ignore" }]}
        />
      </div>
      <DefaultStatus setting="hoverBehavior" overrides={overrides} onReset={onReset} />
      <ToggleRow label="Look toward cursor" checked={settings.followCursor} onCheckedChange={(followCursor) => onSettings({ followCursor })} />
      <DefaultStatus setting="followCursor" overrides={overrides} onReset={onReset} />
      <NumberRow label="Look transition (s)" value={settings.lookTransition} min={0.2} max={3} step={0.1} disabled={!settings.followCursor} onChange={(lookTransition) => onSettings({ lookTransition })} />
      <DefaultStatus setting="lookTransition" overrides={overrides} onReset={onReset} />
      <h2 className={heading}>Appearance</h2>
      <div className={row}>
        Lighting
        <Select<LightingTechnology>
          label="Lighting technology"
          value={settings.lightingTechnology}
          onChange={(lightingTechnology) => onSettings({ lightingTechnology })}
          className="w-40"
          options={(lightingOptions?.length ? lightingOptions : (["auto", "mtoon", "pbr", "unlit"] as LightingTechnology[]))
            .map((value) => ({ value, label: lightingLabels[value] }))}
        />
      </div>
      <DefaultStatus setting="lightingTechnology" overrides={overrides} onReset={onReset} />
    </>
  );
}

const categories = {
  idlePlaylist: { label: "Idle", bundled: bundledClips.idle },
  walkPlaylist: { label: "Movement", bundled: bundledClips.walk },
  reactionPlaylist: { label: "Reactions", bundled: undefined },
  gesturePlaylist: { label: "Gestures", bundled: undefined },
  dancePlaylist: { label: "Dance", bundled: undefined },
} as const;

export function CharacterAnimations({ names, settings, providers, pickMotionFiles, onSettings, overrides, onReset }: {
  settings: SharedSettings;
  names?: Record<string, string>;
  providers: ModelProvider[];
  pickMotionFiles?: ManagementClient["pickMotionFiles"];
  onSettings: (changes: Partial<SharedSettings>) => void;
} & Inheritance) {
  const [category, setCategory] = useState<keyof typeof categories>("idlePlaylist");
  const [error, setError] = useState("");
  const [picking, setPicking] = useState(false);
  const options = (Object.keys(categories) as (keyof typeof categories)[])
    .map((value) => ({ value, label: categories[value].label }));
  const { label, bundled } = categories[category];
  const playlist = settings[category];
  const entries = playlist.clips.map((path, index) => ({ path, weight: playlist.weights?.[index] ?? 1 }));
  const canRestore = bundled && !playlist.clips.includes(bundled.id);
  const canReset = overrides?.[category] !== undefined && onReset;
  const extensions = [...new Set(providers.flatMap((provider) => provider.extensions))];
  const filter: ModelProvider = { id: "animation-files", name: "Animation files", extensions };

  function save(next: typeof entries) {
    onSettings({ [category]: { clips: next.map(({ path }) => path), weights: next.map(({ weight }) => weight) } });
  }

  function add(paths: string[]) {
    if (paths.some((path) => !extensions.some((extension) => path.toLowerCase().endsWith(`.${extension}`)))) {
      setError(`Choose ${extensions.map((extension) => `.${extension}`).join(" or ")} files.`);
      return;
    }
    setError("");
    const seen = new Set(playlist.clips);
    const additions = paths.flatMap((path) => {
      if (seen.has(path)) return [];
      seen.add(path);
      return [{ path, weight: 1 }];
    });
    if (additions.length) save([...entries, ...additions]);
  }

  return (
    <section aria-label="Animation playlists" className="py-1">
      <div className="flex items-center gap-2 border-b border-border px-2 py-2">
        <Select label="Animation category" options={options} value={category}
          className="min-w-0 flex-1" disabled={picking}
          onChange={(value) => { setCategory(value); setError(""); }} />
        {pickMotionFiles ? (
          <Button type="button" variant="outline" className="shrink-0 px-2 py-1.5" disabled={picking || !extensions.length}
            onClick={async () => {
              setPicking(true);
              try {
                const files = await pickMotionFiles(filter, `Add ${label.toLowerCase()} clips`);
                if (files?.length) add(files);
              } catch (error) {
                setError(String(error));
              } finally {
                setPicking(false);
              }
            }}><Plus aria-hidden="true" size={14} /> Add clip…</Button>
        ) : (
          <label className="relative flex shrink-0 cursor-pointer items-center gap-1 rounded border border-border px-2 py-1.5 focus-within:outline-2 focus-within:outline-ring">
            <Plus aria-hidden="true" size={14} /> Add clip…
            <input type="file" multiple aria-label={`Add ${label.toLowerCase()} clip`}
              accept={extensions.map((extension) => `.${extension}`).join(",")}
              disabled={!extensions.length} className="absolute inset-0 w-full cursor-pointer opacity-0"
              onChange={(event) => {
                add(Array.from(event.currentTarget.files ?? [], (file) => file.name));
                event.currentTarget.value = "";
              }} />
          </label>
        )}
        <details key={category} className="relative shrink-0">
          <summary aria-label="Playlist actions" title="Playlist actions"
            className="panel-list-item grid size-8 cursor-pointer list-none place-items-center">
            <Ellipsis aria-hidden="true" size={18} />
          </summary>
          <div className="absolute right-0 z-10 mt-1 grid min-w-max rounded border border-border bg-card p-1 shadow-md"
            onClick={(event) => { event.currentTarget.closest("details")?.removeAttribute("open"); }}>
            <Button type="button" variant="ghost" className="justify-start px-2 py-1.5" disabled={!canRestore}
              onClick={() => { if (bundled) save([...entries, { path: bundled.id, weight: 1 }]); }}>Restore bundled clip</Button>
            <Button type="button" variant="ghost" className="justify-start px-2 py-1.5" disabled={!canReset}
              onClick={() => onReset?.(category)}>Reset category</Button>
          </div>
        </details>
      </div>
      {error && <p role="alert" className="px-3 py-2 text-xs">{error}</p>}
      {entries.length > 0 ? (
        <>
          <div className="mx-2 grid grid-cols-[minmax(0,1fr)_3.5rem_1.75rem] gap-2 px-2 pt-2 pb-1 text-xs text-muted-foreground">
            <span>Clip</span><span>Weight</span>
          </div>
          <ul aria-label={`${label} clips`} className="mx-2">
            {entries.map(({ path, weight }, index) => {
              const name = names?.[path] ?? clipName(path, bundled);
              return (
                <li key={`${index}:${path}`} className="panel-list-item grid min-h-9 grid-cols-[minmax(0,1fr)_3.5rem_1.75rem] items-center gap-2 px-2 py-1">
                  <span className="flex min-w-0 items-center gap-2">
                    <Clapperboard aria-hidden="true" size={15} className="shrink-0 text-muted-foreground" />
                    <span className="truncate" title={name}>{name}</span>
                  </span>
                  <input key={weight} type="number" min={1} max={100}
                    aria-label={`Weight for ${name}`} defaultValue={weight} className={`w-full ${control}`}
                    onBlur={({ currentTarget }) => {
                      const next = currentTarget.valueAsNumber;
                      if (!currentTarget.validity.valid || !Number.isInteger(next)) {
                        currentTarget.value = String(weight);
                      } else if (next !== weight) {
                        save(entries.map((item, position) => position === index ? { ...item, weight: next } : item));
                      }
                    }}
                    onKeyDown={(event) => { if (event.key === "Enter") event.currentTarget.blur(); }} />
                  {bundled && entries.length === 1 ? (
                    <span role="img" aria-label="Last animation locked" title={`Keep at least one clip in ${label}`}
                      className="grid size-7 place-items-center text-muted-foreground"><Lock size={14} /></span>
                  ) : (
                    <Button type="button" variant="ghost" className="size-7 p-0" title="Remove clip" aria-label={`Remove ${name}`}
                      onClick={() => save(entries.filter((_, item) => item !== index))}><Trash2 aria-hidden="true" size={14} /></Button>
                  )}
                </li>
              );
            })}
          </ul>
        </>
      ) : <p className="px-3 py-3 text-sm text-muted-foreground">No clips in {label}.</p>}
    </section>
  );
}

export function CharacterBeta({ settings, onSettings, pickWanderArea, overrides, onReset }: {
  settings: SharedSettings & Pick<Partial<Settings>, "wanderArea">;
  onSettings: (changes: Partial<Settings>) => void;
  pickWanderArea?: ManagementClient["pickWanderArea"];
} & Inheritance) {
  const [selecting, setSelecting] = useState(false);
  const [selectionError, setSelectionError] = useState("");

  async function chooseArea() {
    if (!pickWanderArea || selecting) return;
    setSelecting(true);
    setSelectionError("");
    try {
      const area = await pickWanderArea();
      if (area) onSettings({ wanderArea: area });
    } catch (error) {
      setSelectionError(String(error));
    } finally {
      setSelecting(false);
    }
  }

  return (
    <>
      <h2 className={heading}>Drag physics</h2>
      <label className={row}>
        <span>Drop gravity</span>
        <span className="flex items-center gap-2">
          <Slider
            aria-label="Drop gravity"
            min={0}
            max={2}
            step={0.05}
            value={settings.dragGravity}
            onChange={(dragGravity) => onSettings({ dragGravity })}
            className="w-28"
          />
          <span className="w-16 text-right font-mono text-xs text-muted-foreground">
            {settings.dragGravity <= 0 ? "Off (0g)" : `${settings.dragGravity.toFixed(2)}g`}
          </span>
        </span>
      </label>
      <DefaultStatus setting="dragGravity" overrides={overrides} onReset={onReset} />
      <p className="border-b border-border px-3 py-2 text-xs text-muted-foreground">
        Controls how fast the companion falls back to the floor after being dropped (0 disables falling).
      </p>
      <h2 className={heading}>Inverse kinematics</h2>
      <ToggleRow label="Foot IK" checked={settings.footIk} onCheckedChange={(footIk) => onSettings({ footIk })} />
      <DefaultStatus setting="footIk" overrides={overrides} onReset={onReset} />
      <p className="border-b border-border px-3 py-2 text-xs text-muted-foreground">
        Keeps the supporting foot in place during walking when a stance can be detected.
      </p>
      <h2 className={heading}>Movement</h2>
      <ToggleRow label="Walk Around" checked={settings.behavior === "roam"}
        onCheckedChange={(enabled) => onSettings({ behavior: enabled ? "roam" : "idle" })} />
      <DefaultStatus setting="behavior" overrides={overrides} onReset={onReset} />
      {settings.behavior === "roam" && (
        <>
          <div className={row}>
            Wander bounds
            <Select<WanderMode>
              label="Wander bounds"
              value={settings.wanderMode}
              onChange={(wanderMode) => onSettings({ wanderMode })}
              className="w-36"
              options={[
                { value: "inArea", label: "In area" },
                { value: "fullScreen", label: "Full screen" },
                { value: "offScreen", label: "Allow off-screen" },
              ]}
            />
          </div>
          <DefaultStatus setting="wanderMode" overrides={overrides} onReset={onReset} />
        </>
      )}
      {settings.behavior === "roam" && overrides && settings.wanderMode === "inArea" && (
        <>
          <h2 className={heading}>Desktop area (logical pixels)</h2>
          <div className={row}>
            <span>{settings.wanderArea
              ? `${settings.wanderArea.width} × ${settings.wanderArea.height}`
              : "Default area"}</span>
            <div className="flex gap-1">
              <Button type="button" variant="outline" disabled={selecting || !pickWanderArea}
                onClick={() => void chooseArea()}>{selecting ? "Selecting…" : "Choose area…"}</Button>
              {settings.wanderArea && <Button type="button" variant="ghost" disabled={selecting}
                onClick={() => onSettings({ wanderArea: null })}>Reset area</Button>}
            </div>
          </div>
          {!pickWanderArea && <p className={`${row} text-xs text-muted-foreground`}>Desktop area selection is unavailable on this host.</p>}
          {selectionError && <p role="alert" className={row}>{selectionError}</p>}
        </>
      )}
      {settings.behavior === "roam" && (<>
        <NumberRow label="Travel speed (px/s)" value={settings.roamingSpeed} min={1} max={2000} onChange={(roamingSpeed) => onSettings({ roamingSpeed })} />
        <DefaultStatus setting="roamingSpeed" overrides={overrides} onReset={onReset} />
      </>)}
    </>
  );
}

export function CharacterDebug({ settings, onSettings, stanceDetected }: {
  settings: Settings;
  stanceDetected?: boolean;
  onSettings: (changes: Partial<Settings>) => void;
}) {
  return (
    <>
      <ToggleRow label="Foot IK joints and targets" checked={settings.debugIk} onCheckedChange={(debugIk) => onSettings({ debugIk })} />
      {settings.debugIk && (
        <p className="border-b border-border px-3 py-2 text-xs text-muted-foreground">
          Blue: authored legs · Green: solved joints · Cyan: planted foot · Amber: solve target · Red: target error
        </p>
      )}
      {settings.debugIk && settings.footIk && stanceDetected === false && (
        <p role="status" className="border-b border-border px-3 py-2 text-xs text-muted-foreground">
          No stance detected for this walk clip. Using height correction only.
        </p>
      )}
      <ToggleRow label="Humanoid skeleton (purple)" checked={settings.debugSkeleton} onCheckedChange={(debugSkeleton) => onSettings({ debugSkeleton })} />
      <ToggleRow label="Gaze target and direction" checked={settings.debugGaze} onCheckedChange={(debugGaze) => onSettings({ debugGaze })} />
      {settings.debugGaze && (
        <p className="border-b border-border px-3 py-2 text-xs text-muted-foreground">
          Amber: cursor target · Cyan: head direction
        </p>
      )}
    </>
  );
}

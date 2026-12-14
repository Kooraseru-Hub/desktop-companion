import { Archive, ArrowLeft, ChevronRight, Pencil, Plus, Settings } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { CharacterAnimations, CharacterBehavior, CharacterDebug, CharacterRig, CharacterSettings } from "@/components/CharacterSettings";
import { AppSetup } from "@/components/AppSetup";
import { CharacterSetup } from "@/components/CharacterSetup";
import { sharedKeys } from "@/runtime/client";
import type { CharacterIdentity, CharacterSettings as CharacterPreferences, Language, ManagementClient, ManagementSnapshot, RuntimeSnapshot, SharedSettings } from "@/runtime/client";
import { demoModel } from "@/runtime/mock";

const row = "flex min-h-8 items-center gap-2 border-b border-border px-3 py-1.5";
const sectionHeading = "panel-section-label";

type Screen = "home" | "setup" | "character" | "behavior" | "animations" | "rig" | "details" | "debug" | "settings" | "defaults" | "appSetup";

const titles = {
  home: "Companions",
  setup: "Setup New Character",
  character: "Character settings",
  behavior: "Behavior",
  animations: "Animations",
  rig: "Rig & IK",
  details: "Character details",
  debug: "Debug",
  settings: "Settings",
  defaults: "Companion defaults",
  appSetup: "Set Up Desktop Companion",
} satisfies Record<Screen, string>;

function RuntimeStatus({ runtime }: { runtime: RuntimeSnapshot["runtime"] }) {
  switch (runtime.status) {
    case "mock": return "Demo mode. Changes reset when the window closes.";
    case "unavailable": return "Runtime unavailable";
    case "reachable": return `Runtime executable · v${runtime.version}`;
  }
}

export function App({ client }: { client: ManagementClient }) {
  const [screen, setScreen] = useState<Screen>("home");
  const [snapshot, setSnapshot] = useState<ManagementSnapshot>();
  const [error, setError] = useState("");
  const [pending, setPending] = useState(false);
  const mutating = useRef(false);
  const [rename, setRename] = useState<{ id: string; name: string }>();
  const [selectedId, setSelectedId] = useState<string>();

  useEffect(() => {
    let active = true;
    setSnapshot(undefined);
    setError("");
    client.getSnapshot().then(
      (result) => {
        if (!active) return;
        setSnapshot(result);
        setScreen(result.language === null ? "appSetup" : "home");
      },
      (error) => { if (active) setError(String(error)); },
    );
    return () => { active = false; };
  }, [client]);

  const rendererStatus = snapshot?.rendererStatus;
  const showRendererStatus = screen === "home"
    ? rendererStatus?.startsWith("Could not")
    : (screen === "animations" || screen === "defaults") && rendererStatus?.includes(" · Skipped animation");
  useEffect(() => {
    if (pending || !rendererStatus) return;
    let active = true;
    const timer = window.setTimeout(() => {
      void client.getSnapshot().then(
        (result) => {
          if (active) setSnapshot((current) =>
            current && (current.rendererStatus !== result.rendererStatus || /^(Starting|Loading) /.test(rendererStatus))
              ? { ...current, rendererStatus: result.rendererStatus }
              : current);

        },
        () => {}, // The picker and shutdown briefly suspend management requests.
      );
    }, 900);
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [client, pending, snapshot, rendererStatus]);

  const companions = snapshot?.companions;
  const firstRun = snapshot?.language === null;
  const providers = snapshot?.providers ?? [];
  const capabilities = new Map<string, { name: string; entries: string[] }>();
  for (const [capability, entries] of [
    ["Models", providers],
    ["Animations", snapshot?.motionProviders ?? []],
  ] as const) {
    for (const provider of entries) {
      const item = capabilities.get(provider.id) ?? { name: provider.name, entries: [] };
      item.entries.push(`${capability} (${provider.extensions.map((extension) => `.${extension}`).join(", ")})`);
      capabilities.set(provider.id, item);
    }
  }
  const character = companions?.find(({ id }) => id === selectedId);
  const backTo = ["details", "debug", "behavior", "animations", "rig"].includes(screen) ? "character" : screen === "appSetup" || screen === "defaults" ? "settings" : "home";

  async function mutate(operation: () => ManagementSnapshot | Promise<ManagementSnapshot>, next?: Screen) {
    if (mutating.current) return;
    mutating.current = true;
    setPending(true);
    setError("");
    try {
      setSnapshot(await operation());
      if (next) setScreen(next);
    } catch (error) {
      setError(String(error));
    } finally {
      mutating.current = false;
      setPending(false);
    }
  }

  function saveLanguage(language: Language) {
    void mutate(() => client.setLanguage(language), firstRun ? "home" : "settings");
  }

  function saveCharacter(draft: CharacterIdentity) {
    if (screen === "details" && !character) return;
    void mutate(() => client.save(draft, screen === "details" ? character?.id : undefined), backTo);
  }

  function removeCharacter() {
    if (character) void mutate(() => client.remove(character.id), "home");
  }

  function changeSettings(changes: Partial<CharacterPreferences>) {
    if (!character) return;
    const shared = Object.fromEntries(sharedKeys.filter((key) => key in changes).map((key) => [key, changes[key]]));
    const localChanged = Object.keys(changes).some((key) => !(key in shared));
    void mutate(() => client.update(character.id, {
      ...(localChanged ? { settings: { ...character.settings, ...changes } } : {}),
      ...(Object.keys(shared).length ? { overrides: { ...character.overrides, ...shared } } : {}),
    }));
  }

  function resetOverride(key: keyof SharedSettings) {
    if (!character) return;
    const overrides = { ...character.overrides };
    delete overrides[key];
    void mutate(() => client.update(character.id, { overrides }));
  }

  function changeDefaults(changes: Partial<SharedSettings>) {
    if (snapshot) void mutate(() => client.setDefaults({ ...snapshot.defaults, ...changes }));
  }

  return (
    <div className="flex h-full min-h-0 flex-col bg-background text-sm">
      <header className={`flex h-9 shrink-0 items-center gap-2 px-2 ${screen === "home" ? "justify-end" : "border-b border-border bg-card"}`}>
        {screen === "home" ? (
          <Button disabled={!snapshot || pending} type="button" variant="ghost" aria-label="Settings" title="Settings" className="p-1.5" onClick={() => setScreen("settings")}>
            <Settings aria-hidden="true" size={16} />
          </Button>
        ) : (
          <>
            {!firstRun && (
              <Button type="button" variant="ghost" disabled={pending} aria-label={backTo === "character" ? "Back to character settings" : backTo === "settings" ? "Back to settings" : "Back to companions"} className="p-1.5" onClick={() => { setError(""); setScreen(backTo); }}>
                <ArrowLeft aria-hidden="true" size={16} />
              </Button>
            )}
            <h1 className="min-w-0 truncate text-base font-normal">{screen === "character" ? character?.name ?? titles.character : titles[screen]}</h1>
          </>
        )}
      </header>
      <main
        key={screen}
        aria-label="Companion controls"
        tabIndex={0}
        className="min-h-0 flex-1 overflow-y-auto overscroll-contain focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring"
      >
        {error && <p role="alert" className={`${row} wrap-anywhere whitespace-pre-line`}>{error}</p>}
        <fieldset disabled={pending} className="m-0 min-h-full min-w-0 border-0 p-0">
          {showRendererStatus && <p role="status" className={`${row} wrap-anywhere text-xs text-muted-foreground`}>{rendererStatus}</p>}
          {screen === "appSetup" && snapshot && <AppSetup firstRun={firstRun} language={snapshot.language} onSave={saveLanguage} />}
          {screen === "home" && (
            companions ? (
              companions.length > 0 ? (
                <section aria-labelledby="companions">
                  <h1 id="companions" className={sectionHeading}>Companions</h1>
                  <ul aria-labelledby="companions">
                    {companions.map((character) => (
                      <li key={character.id} className="panel-list-item mx-2 flex min-h-10 items-center">
                        {rename?.id === character.id ? (
                          <form className="flex min-w-0 flex-1 items-center gap-1 px-2" onSubmit={(event) => {
                            event.preventDefault();
                            const name = rename.name.trim();
                            if (!name) return;
                            if (name === character.name) {
                              setRename(undefined);
                              return;
                            }
                            void mutate(async () => {
                              const result = await client.save({ name, model: character.model, provider: character.provider }, character.id);
                              setRename(undefined);
                              return result;
                            });
                          }}>
                            <input autoFocus aria-label="Companion name" maxLength={100}
                              className="w-full min-w-0 rounded-sm border border-border bg-background px-1.5 py-0.5"
                              value={rename.name} onChange={(event) => setRename({ id: character.id, name: event.target.value })}
                              onKeyDown={(event) => { if (event.key === "Escape") setRename(undefined); }} />
                            <Button type="submit" variant="outline" disabled={!rename.name.trim()}>Save</Button>
                            <Button type="button" variant="ghost" onClick={() => setRename(undefined)}>Cancel</Button>
                          </form>
                        ) : (
                          <>
                            <Button type="button" variant="ghost" className="min-w-0 flex-1 justify-between rounded-none text-foreground" onClick={() => { setSelectedId(character.id); setScreen("character"); }}>
                              <span className="truncate">{character.name}</span>
                              <ChevronRight aria-hidden="true" size={14} className="shrink-0" />
                            </Button>
                            <Button type="button" variant="ghost" className="p-1.5" title="Rename"
                              aria-label={`Rename ${character.name}`} onClick={() => setRename({ id: character.id, name: character.name })}>
                              <Pencil aria-hidden="true" size={14} />
                            </Button>
                          </>
                        )}
                        <label className="flex min-h-8 items-center gap-1.5 px-3 text-xs text-muted-foreground">
                          <Switch
                            aria-label={`Enable ${character.name}`}
                            checked={character.enabled}
                            onCheckedChange={(enabled) => void mutate(() => client.update(character.id, { enabled }))}
                          />
                          {character.enabled ? "On" : "Off"}
                        </label>
                      </li>
                    ))}
                  </ul>
                  <Button type="button" variant="ghost" className="w-full justify-start rounded-none px-3" onClick={() => setScreen("setup")}>
                    <Plus aria-hidden="true" size={14} /> Setup New Character
                  </Button>
                </section>
              ) : (
                <div className="grid min-h-64 content-center justify-items-center gap-4 px-4 pt-2 pb-8 text-center">
                  <h1 className="text-base font-semibold">No companions yet</h1>
                  <Button type="button" variant="outline" className="bg-button text-button-text" onClick={() => setScreen("setup")}>
                    <Plus aria-hidden="true" size={14} /> Setup New Character
                  </Button>
                </div>
              )
            ) : (
              !error && <p role="status" className={`${row} text-muted-foreground`}>Checking runtime…</p>
            )
          )}
          {screen === "setup" && <CharacterSetup providers={providers} pickAsset={client.pickAsset} initialModel={client.pickAsset ? undefined : demoModel} onSave={saveCharacter} onRemove={removeCharacter} />}
          {screen === "details" && character && (
            <CharacterSetup character={character} providers={providers} pickAsset={client.pickAsset} onSave={saveCharacter} onRemove={removeCharacter} />
          )}
          {screen === "character" && character && (
            <CharacterSettings
              character={character}
              onSettings={changeSettings}
              onEnabled={(enabled) => void mutate(() => client.update(character.id, { enabled }))}
              openBehavior={() => setScreen("behavior")}
              openAnimations={() => setScreen("animations")}
              openRig={() => setScreen("rig")}
              openDebug={() => setScreen("debug")}
              openDetails={() => setScreen("details")}
            />
          )}
          {screen === "behavior" && character && <CharacterBehavior settings={character.settings} onSettings={changeSettings} pickWanderArea={client.pickWanderArea} overrides={character.overrides} onReset={resetOverride} />}
          {screen === "animations" && character && (
            <CharacterAnimations names={snapshot?.motionNames} settings={character.settings} providers={snapshot?.motionProviders ?? []} pickMotionFiles={client.pickMotionFiles} onSettings={changeSettings} overrides={character.overrides} onReset={resetOverride} />
          )}
          {screen === "rig" && character && <CharacterRig settings={character.settings} onSettings={changeSettings} />}
          {screen === "debug" && character && <CharacterDebug settings={character.settings} onSettings={changeSettings} />}
          {screen === "defaults" && snapshot && (
            <>
              <CharacterBehavior settings={snapshot.defaults} onSettings={changeDefaults} />
              <h2 className={sectionHeading}>Animations</h2>
              <CharacterAnimations names={snapshot?.motionNames} settings={snapshot.defaults} providers={snapshot.motionProviders}
                pickMotionFiles={client.pickMotionFiles} onSettings={changeDefaults} />
            </>
          )}
          {screen === "settings" && (
            <>
              <Button type="button" variant="ghost" className="w-full justify-between rounded-none text-foreground" onClick={() => setScreen("appSetup")}>
                Interface language <ChevronRight size={14} aria-hidden="true" />
              </Button>
              <Button type="button" variant="ghost" className="w-full justify-between rounded-none text-foreground" onClick={() => setScreen("defaults")}>
                Companion defaults <ChevronRight size={14} aria-hidden="true" />
              </Button>
              <h2 className={sectionHeading}><Archive aria-hidden="true" size={14} /> Provider capabilities</h2>
              {Array.from(capabilities, ([id, provider]) => (
                <div key={id} className={`${row} flex-wrap`}>
                  <span>{provider.name}</span>
                  <span className="text-xs text-muted-foreground">{provider.entries.join(" · ")}</span>
                </div>
              ))}
              {snapshot && capabilities.size === 0 && <p className={row}>No providers available</p>}
              <h2 className={sectionHeading}>Runtime</h2>
              <p role="status" className={`${row} text-muted-foreground`}>
                {snapshot ? <RuntimeStatus runtime={snapshot.runtime} /> : "Checking runtime…"}
              </p>
            </>
          )}
        </fieldset>
      </main>
    </div>
  );
}

import type { CharacterIdentity, DanceCommand, DragHitArea, Language, ManagedCharacter, ManagementClient, ManagementSnapshot, SharedSettings, WanderArea } from "./client";

export type Request =
  | { action: "snapshot" }
  | { action: "shutdown" }
  | { action: "setLanguage"; language: Language }
  | { action: "setDragHitArea"; mode: DragHitArea }
  | { action: "setPauseProcesses"; processes: string[] }
  | { action: "save"; identity: CharacterIdentity; id?: string }
  | { action: "setDefaults"; defaults: SharedSettings }
  | { action: "setWanderArea"; area: WanderArea }
  | { action: "syncCharacter"; id: string }
  | ({ action: "update"; id: string } & Partial<Pick<ManagedCharacter, "enabled" | "settings" | "overrides">>)
  | { action: "resetPosition"; id: string }
  | { action: "remove"; id: string }
  | { action: "danceControl"; characterId: string; command: DanceCommand };

export type RuntimeManagementSnapshot = Omit<ManagementSnapshot, "runtime"> & {
  runtimeVersion: string;
  animationDirectory?: string | null;
};

export function managementClient(send: (value: Request) => Promise<RuntimeManagementSnapshot>) {
  let animationDirectory: string | undefined;
  async function request(value: Request): Promise<ManagementSnapshot> {
    const { runtimeVersion, animationDirectory: directory, ...snapshot } = await send(value);
    animationDirectory = directory ?? undefined;
    return { ...snapshot, runtime: { status: "reachable", version: runtimeVersion } };
  }
  const client: ManagementClient = {
    getSnapshot: () => request({ action: "snapshot" }),
    setLanguage: (language) => request({ action: "setLanguage", language }),
    setDragHitArea: (mode) => request({ action: "setDragHitArea", mode }),
    setPauseProcesses: (processes) => request({ action: "setPauseProcesses", processes }),
    save: (identity, id) => request({ action: "save", identity, id }),
    setDefaults: (defaults) => request({ action: "setDefaults", defaults }),
    setWanderArea: (area) => request({ action: "setWanderArea", area }),
    syncCharacter: (id) => request({ action: "syncCharacter", id }),
    update: (id, changes) => request({ action: "update", id, ...changes }),
    resetPosition: (id) => request({ action: "resetPosition", id }),
    remove: (id) => request({ action: "remove", id }),
    danceControl: (characterId, command) => request({ action: "danceControl", characterId, command }),
  };
  return { client, animationDirectory: () => animationDirectory };
}

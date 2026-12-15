import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import type { CharacterIdentity, DragHitArea, Language, ManagedCharacter, ManagementClient, ManagementSnapshot, SharedSettings, WanderArea } from "./client";

type Request =
  | { action: "snapshot" }
  | { action: "shutdown" }
  | { action: "setLanguage"; language: Language }
  | { action: "setDragHitArea"; mode: DragHitArea }
  | { action: "save"; identity: CharacterIdentity; id?: string }
  | { action: "setDefaults"; defaults: SharedSettings }
  | ({ action: "update"; id: string } & Partial<Pick<ManagedCharacter, "enabled" | "settings" | "overrides">>)
  | { action: "remove"; id: string };

let animationDirectory: string | undefined;

async function request(value: Request): Promise<ManagementSnapshot> {
  const { runtimeVersion, animationDirectory: directory, ...snapshot } = await invoke<Omit<ManagementSnapshot, "runtime"> & {
    runtimeVersion: string;
    animationDirectory?: string | null;
  }>("management_request", { request: value });
  animationDirectory = directory ?? undefined;
  return { ...snapshot, runtime: { status: "reachable", version: runtimeVersion } };
}

export const tauriClient: ManagementClient = {
  getSnapshot: () => request({ action: "snapshot" }),
  setLanguage: (language) => request({ action: "setLanguage", language }),
  setDragHitArea: (mode) => request({ action: "setDragHitArea", mode }),
  save: (identity, id) => request({ action: "save", identity, id }),
  setDefaults: (defaults) => request({ action: "setDefaults", defaults }),
  update: (id, changes) => request({ action: "update", id, ...changes }),
  remove: (id) => request({ action: "remove", id }),
  pickWanderArea: /Linux/.test(navigator.userAgent) ? () => invoke<WanderArea | null>("pick_wander_area") : undefined,
  pickMotionFiles: (provider, title) => open({
    title,
    multiple: true,
    defaultPath: animationDirectory,
    filters: [{ name: provider.name, extensions: provider.extensions }],
  }),
  pickAsset: (provider, title) => open({
    title,
    filters: [{ name: provider.name, extensions: provider.extensions }],
  }),
};

export interface CompanionSummary {
  id: string;
  name: string;
}

export interface RuntimeSnapshot {
  companions: CompanionSummary[];
  runtime:
    | { status: "mock" }
    | { status: "unavailable" }
    | { status: "reachable"; version: string };
}

export interface WanderArea {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface Playlist {
  clips: string[];
  weights?: number[];
}

export const bundledClips = {
  idle: { id: "bundled:idle", name: "Bundled idle" },
  walk: { id: "bundled:walk", name: "Bundled walk" },
} as const;

export interface SharedSettings {
  behaviorProfile: "interactive" | "ambient" | "stationary";
  behavior: "idle" | "roam";
  roamingSpeed: number;
  followCursor: boolean;
  lookTransition: number;
  idlePlaylist: Playlist;
  walkPlaylist: Playlist;
  reactionPlaylist: Playlist;
  gesturePlaylist: Playlist;
  dancePlaylist: Playlist;
}

export type Overrides = Partial<SharedSettings>;

export const sharedKeys = [
  "behaviorProfile", "behavior", "roamingSpeed", "followCursor", "lookTransition",
  "idlePlaylist", "walkPlaylist", "reactionPlaylist", "gesturePlaylist", "dancePlaylist",
] as const satisfies readonly (keyof SharedSettings)[];

export interface CharacterSettings extends SharedSettings {
  wanderArea?: WanderArea | null;
  size: number;
  roamingWidth: number;
  roamingHeight: number;
  footIk: boolean;
  debugIk: boolean;
  debugSkeleton: boolean;
  debugGaze: boolean;
}

export type Language = "system" | "en";

export interface ModelProvider {
  id: string;
  name: string;
  extensions: string[];
}

export interface CharacterIdentity {
  name: string;
  model: string;
  provider: string;
}

export interface ManagedCharacter extends CharacterIdentity {
  id: string;
  enabled: boolean;
  settings: CharacterSettings;
  overrides: Overrides;
}

export interface BuiltInPlugin {
  id: string;
  name: string;
  enabled: boolean;
  modelExtensions: string[];
  motionExtensions: string[];
  sourceExtensions: string[];
  developmentMotion: boolean;
}

export interface ManagementSnapshot extends Omit<RuntimeSnapshot, "companions"> {
  companions: ManagedCharacter[];
  providers: ModelProvider[];
  motionProviders: ModelProvider[];
  builtInPlugins?: BuiltInPlugin[];
  language: Language | null;
  rendererStatus?: string;
  footPlantStatus?: { characterId: string; stanceDetected: boolean } | null;
  motionNames?: Record<string, string>;
  defaults: SharedSettings;
  dragHitArea: DragHitArea;
}

type Mutation = ManagementSnapshot | Promise<ManagementSnapshot>;

export type DragHitArea = "silhouette" | "bounds";

export interface ManagementClient {
  getSnapshot(): Promise<ManagementSnapshot>;
  setLanguage(language: Language): Mutation;
  setDragHitArea(mode: DragHitArea): Mutation;
  save(identity: CharacterIdentity, id?: string): Mutation;
  setDefaults(defaults: SharedSettings): Mutation;
  update(id: string, changes: Partial<Pick<ManagedCharacter, "enabled" | "settings" | "overrides">>): Mutation;
  remove(id: string): Mutation;
  pickWanderArea?: () => Promise<WanderArea | null>;
  pickMotionFiles?: (provider: ModelProvider, title: string) => Promise<string[] | null>;
  pickAsset?: (provider: ModelProvider, title: string) => Promise<string | null>;
}

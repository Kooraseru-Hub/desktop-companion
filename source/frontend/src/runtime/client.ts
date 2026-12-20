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
  names?: string[];
}

export const bundledClips = {
  idle: { id: "bundled:idle", name: "Bundled idle" },
  walk: { id: "bundled:walk", name: "Bundled walk" },
} as const;

export type LightingTechnology = "auto" | "mtoon" | "pbr" | "unlit";
export type WanderMode = "inArea" | "fullScreen" | "offScreen";

export interface SharedSettings {
  size: number;
  behaviorProfile: "interactive" | "stationary";
  behavior: "idle" | "roam";
  roamingSpeed: number;
  footIk: boolean;
  dragGravity: number;
  danceLockX: boolean;
  danceLockY: boolean;
  danceLockZ: boolean;
  hoverBehavior: "stop" | "ignore";
  followCursor: boolean;
  lookTransition: number;
  windowOffsetEnabled: boolean;
  windowOffsetY: number;
  windowOffsetZ: number;
  windowPaneDepth: number;
  lightingTechnology: LightingTechnology;
  wanderMode: WanderMode;
  idlePlaylist: Playlist;
  walkPlaylist: Playlist;
  sitPlaylist: Playlist;
  layPlaylist: Playlist;
  reactionPlaylist: Playlist;
  gesturePlaylist: Playlist;
  dancePlaylist: Playlist;
}

export type Overrides = Partial<SharedSettings>;

export const sharedKeys = [
  "size", "behaviorProfile", "behavior", "roamingSpeed", "followCursor", "lookTransition", "windowOffsetEnabled", "windowOffsetY", "windowOffsetZ", "windowPaneDepth", "lightingTechnology", "footIk", "dragGravity", "hoverBehavior",
  "idlePlaylist", "walkPlaylist", "sitPlaylist", "layPlaylist", "reactionPlaylist", "gesturePlaylist", "dancePlaylist",
] as const satisfies readonly (keyof SharedSettings)[];

export interface CharacterSettings extends SharedSettings {
  wanderArea?: WanderArea | null;
  roamingWidth: number;
  roamingHeight: number;
  debugIk: boolean;
  debugSkeleton: boolean;
  debugGaze: boolean;
}

export type Language = "system" | "en";

export interface ModelProvider {
  id: string;
  name: string;
  extensions: string[];
  lightingTechnologies?: LightingTechnology[];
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
  taskbarPlacement?: { x: number; y: number; window?: string; windowOffset?: number; panel?: { id: string; along: number }; supportEdge?: boolean } | null;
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

export interface DancePlayback {
  characterId: string;
  clip: string;
  playing: boolean;
  positionSeconds: number;
  durationSeconds: number;
  volume: number;
  hasAudio: boolean;
  updatedUnixMs: number;
}

export type DanceCommand =
  | { type: "play"; clip: string }
  | { type: "pause" }
  | { type: "resume" }
  | { type: "stop" }
  | { type: "seek"; seconds: number }
  | { type: "setVolume"; volume: number }
  | { type: "pairAudio"; clip: string; audioPath: string | null };

export interface ManagementSnapshot extends Omit<RuntimeSnapshot, "companions"> {
  companions: ManagedCharacter[];
  providers: ModelProvider[];
  motionProviders: ModelProvider[];
  builtInPlugins?: BuiltInPlugin[];
  language: Language | null;
  rendererStatus?: string;
  footPlantStatuses?: { characterId: string; stanceDetected: boolean }[];
  motionNames?: Record<string, string>;
  defaults: SharedSettings;
  wanderArea?: WanderArea | null;
  dragHitArea: DragHitArea;
  pauseProcesses?: string[];
  dance?: DancePlayback | null;
}

type Mutation = ManagementSnapshot | Promise<ManagementSnapshot>;

export type DragHitArea = "silhouette" | "bounds";

export interface ManagementClient {
  getSnapshot(): Promise<ManagementSnapshot>;
  takeDestination?: () => Promise<string | null>;
  watchDesktop?: (onDestination: () => void, onRefresh: () => void) => Promise<() => void>;
  setLanguage(language: Language): Mutation;
  setDragHitArea(mode: DragHitArea): Mutation;
  setPauseProcesses(processes: string[]): Mutation;
  save(identity: CharacterIdentity, id?: string): Mutation;
  setDefaults(defaults: SharedSettings): Mutation;
  setWanderArea(area: WanderArea): Mutation;
  syncCharacter(id: string): Mutation;
  update(id: string, changes: Partial<Pick<ManagedCharacter, "enabled" | "settings" | "overrides">>): Mutation;
  resetPosition(id: string): Mutation;
  remove(id: string): Mutation;
  danceControl(characterId: string, command: DanceCommand): Mutation;
  pickWanderArea?: () => Promise<WanderArea | null>;
  pickMotionFiles?: (provider: ModelProvider, title: string) => Promise<string[] | null>;
  pickAsset?: (provider: ModelProvider, title: string) => Promise<string | null>;
  pickAudioFile?: () => Promise<string | null>;
}

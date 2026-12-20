import { bundledClips, sharedKeys } from "./client";
import type { DragHitArea, Language, ManagedCharacter, ManagementClient, ManagementSnapshot, ModelProvider, RuntimeSnapshot, CharacterSettings, SharedSettings } from "./client";

export const demoModel = "demo.vrm";
const vrm: ModelProvider = {
  id: "org.desktop-companion.vrm",
  name: "VRM",
  extensions: ["vrm"],
  lightingTechnologies: ["auto", "mtoon", "unlit"],
};

const empty = { clips: [] };
const sharedDefaults: SharedSettings = {
  size: 100,
  behaviorProfile: "interactive",
  behavior: "roam",
  roamingSpeed: 50,
  footIk: false,
  dragGravity: 0,
  danceLockX: false,
  danceLockY: false,
  danceLockZ: false,
  hoverBehavior: "stop",
  followCursor: false,
  lookTransition: 0.2,
  windowOffsetEnabled: false,
  windowOffsetY: 0,
  windowOffsetZ: 0,
  windowPaneDepth: 0,
  lightingTechnology: "auto",
  wanderMode: "fullScreen",
  idlePlaylist: { clips: [bundledClips.idle.id], weights: [1] },
  walkPlaylist: { clips: [bundledClips.walk.id], weights: [1] },
  sitPlaylist: empty,
  layPlaylist: empty,
  reactionPlaylist: empty,
  gesturePlaylist: empty,
  dancePlaylist: empty,
};

const defaultSettings: CharacterSettings = {
  ...sharedDefaults,
  size: 100,
  roamingWidth: 1920,
  roamingHeight: 1080,
  debugIk: false,
  debugSkeleton: false,
  debugGaze: false,
};

export function createMockClient(
  initial: RuntimeSnapshot = { companions: [], runtime: { status: "mock" } },
  initialLanguage: Language | null = "system",
): ManagementClient {
  const characters = new Map<string, ManagedCharacter>(initial.companions.map(({ id, name }) => [
    id, { id, name, model: demoModel, provider: vrm.id, enabled: true, overrides: {}, settings: { ...defaultSettings } },
  ]));
  let nextId = 0;
  let language = initialLanguage;
  let defaults = sharedDefaults;
  let dragHitArea: DragHitArea = "silhouette";
  let pauseProcesses: string[] = [];
  let wanderArea: ManagementSnapshot["wanderArea"] = null;
  const snapshot = (): ManagementSnapshot => ({
    language,
    providers: [vrm],
    motionProviders: [{ ...vrm, extensions: ["vrma", "dcmotion"] }],
    builtInPlugins: [
      { id: vrm.id, name: vrm.name, enabled: true, modelExtensions: vrm.extensions,
        motionExtensions: ["vrma"], sourceExtensions: [], developmentMotion: false },
      { id: "org.desktop-companion.unity", name: "Unity", enabled: true, modelExtensions: [],
        motionExtensions: [], sourceExtensions: ["anim"], developmentMotion: true },
    ],
    defaults,
    wanderArea,
    dragHitArea,
    pauseProcesses,
    companions: Array.from(characters.values(), (item) => ({
      ...item,
      settings: {
        ...item.settings, ...defaults, ...item.overrides, wanderMode: defaults.wanderMode,
        danceLockX: defaults.danceLockX, danceLockY: defaults.danceLockY, danceLockZ: defaults.danceLockZ,
      },
    })),
    runtime: initial.runtime,
  });

  return {
    pickWanderArea: async () => ({ x: 80, y: 120, width: 960, height: 540 }),
    getSnapshot: async () => snapshot(),
    setLanguage(value) {
      language = value;
      return snapshot();
    },
    setDragHitArea(mode) {
      dragHitArea = mode;
      return snapshot();
    },
    setPauseProcesses(processes) {
      pauseProcesses = processes;
      return snapshot();
    },
    save(identity, id) {
      if (id === undefined) {
        do {
          id = `demo-${++nextId}`;
        } while (characters.has(id));
        characters.set(id, { ...identity, id, enabled: true, overrides: {}, settings: { ...defaultSettings } });
      } else {
        const existing = characters.get(id);
        if (existing) characters.set(id, { ...existing, ...identity });
      }
      return snapshot();
    },
    setDefaults(value) {
      defaults = value;
      return snapshot();
    },
    setWanderArea(area) {
      wanderArea = area;
      defaults = { ...defaults, wanderMode: "inArea" };
      return snapshot();
    },
    syncCharacter(id) {
      const existing = characters.get(id);
      if (existing) characters.set(id, { ...existing, overrides: {} });
      return snapshot();
    },
    update(id, changes) {
      const existing = characters.get(id);
      if (existing) {
        const next = { ...existing, ...changes };
        if (changes.overrides) {
          const effective = { ...defaults, ...existing.overrides, ...changes.overrides };
          const independent = Object.keys(existing.overrides).length > 0
            || sharedKeys.some((key) => JSON.stringify(effective[key]) !== JSON.stringify(defaults[key]));
          next.overrides = independent
            ? Object.fromEntries(sharedKeys.map((key) => [key, effective[key]]))
            : {};
        }
        characters.set(id, next);
      }
      return snapshot();
    },
    resetPosition: snapshot,
    remove(id) {
      characters.delete(id);
      return snapshot();
    },
    danceControl: () => snapshot(),
  };
}
